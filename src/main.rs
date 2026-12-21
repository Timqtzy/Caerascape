#![cfg_attr(windows, windows_subsystem = "windows")]
mod bridge;
mod controls;
mod desktop;
mod media;
mod native;
mod performance;
#[cfg(windows)]
mod personalize;
#[cfg(windows)]
mod policy;
mod preferences;
mod scene;
#[cfg(target_os = "linux")]
mod startup;
#[cfg(target_os = "linux")]
mod storage;
use desktop::Player;
use eframe::egui::*;
use media::*;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
mod display;
mod engine_status;
#[cfg(target_os = "linux")]
mod gnome;
#[cfg(windows)]
mod tray;
mod workshop;
use std::collections::HashMap;
const MINT: Color32 = Color32::from_rgb(187, 209, 255);
const BASE: Color32 = Color32::from_rgb(17, 18, 21);
const PANEL: Color32 = Color32::from_rgb(24, 25, 29);
const TILE: Color32 = Color32::from_rgb(37, 39, 45);
const DIM: Color32 = Color32::from_rgb(160, 164, 176);
#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct Settings {
    project: HashMap<String, serde_json::Value>,
    #[serde(skip)]
    options: preferences::Options,
    scheme: [u8; 3],
    filter: usize,
    brightness: i32,
    contrast: i32,
    saturation: i32,
    mute: bool,
    speed: f32,
    cover: bool,
    flip: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            project: Default::default(),
            options: Default::default(),
            scheme: [0; 3],
            filter: 0,
            brightness: 0,
            contrast: 0,
            saturation: 0,
            speed: 1.,
            mute: false,
            cover: true,
            flip: false,
        }
    }
}
#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Library {
    options: preferences::Options,
    displays: HashMap<String, Profile>,
    roots: Vec<PathBuf>,
    workshop_ids: std::collections::BTreeSet<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pending_gnome: Option<Assignment>,
    titles: HashMap<PathBuf, String>,
    imports: Vec<PathBuf>,
    queue: Vec<PathBuf>,
    minutes: u32,
    settings: Settings,
}
impl Default for Library {
    fn default() -> Self {
        Self {
            options: Default::default(),
            imports: vec![],
            displays: HashMap::new(),
            roots: vec![],
            workshop_ids: Default::default(),
            pending_gnome: None,
            titles: HashMap::new(),
            queue: vec![],
            minutes: 5,
            settings: Settings::default(),
        }
    }
}
struct Active {
    texture: Option<TextureHandle>,
    desktop: Player,
    clip: Arc<Clip>,
    path: PathBuf,
    since: Instant,
    rotating: bool,
}

#[derive(Clone, Serialize, Deserialize)]
struct Assignment {
    path: PathBuf,
    settings: Settings,
}
#[derive(Clone, Serialize, Deserialize)]
struct Profile {
    #[serde(default)]
    applied: Option<Assignment>,
    choice: PathBuf,
    settings: Settings,
    queue: Vec<PathBuf>,
    minutes: u32,
}

#[test]
fn browsing_and_unapplied_settings_do_not_replace_saved_monitors() {
    let mut library = Library::default();
    for (id, path, mute) in [("left", "one.png", true), ("right", "two.jpg", false)] {
        let mut profile: Profile =
            serde_json::from_str(r#"{"choice":"legacy.png","settings":{},"queue":[],"minutes":5}"#)
                .unwrap();
        assert!(profile.applied.is_none());
        profile.applied = Some(Assignment {
            path: path.into(),
            settings: Settings {
                mute,
                ..Default::default()
            },
        });
        profile.choice = "preview.png".into();
        profile.settings.mute = !mute;
        library.displays.insert(id.into(), profile);
    }
    let restored: Library = serde_json::from_slice(&serde_json::to_vec(&library).unwrap()).unwrap();
    let left = restored.displays["left"].applied.as_ref().unwrap();
    let right = restored.displays["right"].applied.as_ref().unwrap();
    assert_eq!(left.path, PathBuf::from("one.png"));
    assert_eq!(right.path, PathBuf::from("two.jpg"));
    assert!(left.settings.mute);
    assert!(!right.settings.mute);
}
#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Library,
    Playlist,
    Workshop,
}
// Keep unaffected renderers (including playlist progress) alive. A moved
// display needs a new child window even when its device path is unchanged.
fn retain_players<T>(
    players: &mut HashMap<String, T>,
    old: &[display::Display],
    new: &[display::Display],
) {
    players.retain(|key, _| old.iter().any(|d| d.id == *key && new.contains(d)));
}
struct App {
    property_cache: HashMap<PathBuf, serde_json::Value>,
    background: bool,
    #[cfg(windows)]
    shell: personalize::Shell,
    #[cfg(target_os = "linux")]
    optimizer: Option<std::sync::mpsc::Receiver<String>>,
    dialog: Option<preferences::Dialog>,
    #[cfg(windows)]
    tray: Option<tray::Tray>,
    #[cfg(windows)]
    restore_at: Option<Instant>,
    #[cfg(windows)]
    retries: u8,
    #[cfg(windows)]
    scan_at: Instant,
    #[cfg(windows)]
    rebuild_hosts: bool,
    config: PathBuf,
    lib: Library,
    paths: Vec<PathBuf>,
    covers: Vec<Option<TextureHandle>>,
    clip: Option<Arc<Clip>>,
    preview: Option<(usize, TextureHandle)>,
    playing: HashMap<String, Active>,
    displays: Vec<display::Display>,
    screen: usize,
    tab: Tab,
    search: String,
    message: String,
    steam: workshop::Steam,
    check_steam: Instant,
    workshop_input: String,
    items: Vec<workshop::Item>,
    posters: Vec<Option<TextureHandle>>,
    work: usize,
}
impl App {
    fn style(ctx: &Context) {
        let mut style = Style {
            visuals: Visuals::dark(),
            ..Default::default()
        };
        let v = &mut style.visuals;
        v.panel_fill = BASE;
        v.extreme_bg_color = TILE;
        v.faint_bg_color = PANEL;
        v.widgets.inactive.bg_fill = TILE;
        v.widgets.inactive.weak_bg_fill = TILE;
        v.widgets.noninteractive.bg_stroke = Stroke::new(1_f32, Color32::from_gray(46));
        v.selection.bg_fill = Color32::from_rgb(49, 58, 80);
        v.selection.stroke = Stroke::new(1_f32, MINT);
        v.override_text_color = Some(Color32::from_gray(232));
        style.spacing.item_spacing = vec2(10., 12.);
        style.spacing.button_padding = vec2(13., 8.);
        style
            .text_styles
            .insert(TextStyle::Body, FontId::proportional(14.));
        style
            .text_styles
            .insert(TextStyle::Button, FontId::proportional(14.));
        ctx.set_style(style);
        for file in [
            "C:/Windows/Fonts/msyh.ttc",
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        ] {
            if let Ok(bytes) = fs::read(file) {
                let mut fonts = FontDefinitions::default();
                fonts
                    .font_data
                    .insert("cjk".into(), Arc::new(FontData::from_owned(bytes)));
                fonts
                    .families
                    .entry(FontFamily::Proportional)
                    .or_default()
                    .push("cjk".into());
                ctx.set_fonts(fonts);
                break;
            }
        }
    }
    fn new(
        ctx: &Context,
        paths: Vec<PathBuf>,
        background: bool,
        #[cfg(windows)] tray: Option<tray::Tray>,
    ) -> Self {
        Self::from_config(
            ctx,
            paths,
            background,
            data_dir().join("library.json"),
            #[cfg(windows)]
            tray,
        )
    }
    fn from_config(
        ctx: &Context,
        mut paths: Vec<PathBuf>,
        background: bool,
        config: PathBuf,
        #[cfg(windows)] tray: Option<tray::Tray>,
    ) -> Self {
        if !background {
            Self::style(ctx);
        }
        let arg = std::env::args().nth(1);
        let mut lib: Library = fs::read(&config)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        if let Some(root) = workshop::portable().first() {
            let relocate = |p: &mut PathBuf| {
                if let Some(id) = p.parent().and_then(|d| d.file_name())
                    && id.to_string_lossy().parse::<u64>().is_ok()
                {
                    let project = root.join(id).join("project.json");
                    if bridge::is_project(&project) {
                        *p = project;
                        return;
                    }
                }
                if !live(p) || p.is_file() {
                    return;
                }
                if let (Some(id), Some(file)) =
                    (p.parent().and_then(|d| d.file_name()), p.file_name())
                    && id.to_string_lossy().parse::<u64>().is_ok()
                {
                    let new = root.join(id).join(file);
                    if new.is_file() {
                        *p = new;
                    }
                }
            };
            for p in lib.imports.iter_mut().chain(&mut lib.queue) {
                relocate(p);
            }
            lib.titles = lib
                .titles
                .into_iter()
                .map(|(mut p, t)| {
                    relocate(&mut p);
                    (p, t)
                })
                .collect();
            for prof in lib.displays.values_mut() {
                relocate(&mut prof.choice);
                if let Some(saved) = &mut prof.applied {
                    relocate(&mut saved.path);
                }
                for p in &mut prof.queue {
                    relocate(p);
                }
            }
        }
        paths.extend(lib.imports.clone());
        let covers = if background {
            vec![]
        } else {
            paths.iter().map(|p| thumb(ctx, p)).collect()
        };
        let mut a = Self {
            property_cache: Default::default(),
            background,
            #[cfg(windows)]
            tray,
            #[cfg(windows)]
            restore_at: None,
            #[cfg(windows)]
            retries: 0,
            #[cfg(windows)]
            scan_at: Instant::now() + Duration::from_secs(2),
            #[cfg(windows)]
            rebuild_hosts: false,
            #[cfg(windows)]
            shell: Default::default(),
            #[cfg(target_os = "linux")]
            optimizer: None,
            dialog: None,
            config,
            lib,
            paths,
            covers,
            clip: None,
            preview: None,
            playing: HashMap::new(),
            displays: vec![],
            screen: 0,
            tab: Tab::Library,
            search: String::new(),
            message: String::new(),
            steam: workshop::Steam::default(),
            check_steam: Instant::now(),
            workshop_input: String::new(),
            items: vec![],
            posters: vec![],
            work: 0,
        };
        a.appearance(ctx);
        a.refresh();
        // Older releases stored only the selected path. Import that path once
        // on an explicit upgrade of a running installation.
        if arg.as_deref() == Some("--upgrade-tray") {
            for prof in a.lib.displays.values_mut() {
                if prof.applied.is_none() && bridge::is_project(&prof.choice) {
                    prof.applied = Some(Assignment {
                        path: prof.choice.clone(),
                        settings: prof.settings.clone(),
                    });
                }
            }
        }
        let resume = matches!(arg.as_deref(), Some("--resume" | "--tray")) || cfg!(windows);
        match arg.as_deref() {
            Some("--workshop" | "--tray" | "--resume" | "--upgrade-tray") | None
                if arg.is_some() || !workshop::portable().is_empty() =>
            {
                a.tab = Tab::Workshop;
                if !background {
                    a.scan(ctx);
                }
            }
            _ => {}
        }
        #[cfg(target_os = "linux")]
        let pending = gnome::session() && a.lib.pending_gnome.is_some();
        #[cfg(not(target_os = "linux"))]
        let pending = false;
        #[cfg(target_os = "linux")]
        let resume = !background && (resume || pending || startup::enabled());
        #[cfg(not(target_os = "linux"))]
        let resume = resume || pending;
        if resume {
            a.restore();
            if let Some(index) = a
                .items
                .iter()
                .position(|item| item.media.as_ref() == Some(&a.profile().choice))
            {
                a.work = index;
            }
        }
        #[cfg(windows)]
        if a.tray.is_none() {
            a.message
                .push_str("  Tray unavailable. Keep this window open for playback.");
        }
        #[cfg(windows)]
        if let Err(e) = a.shell.set(a.lib.options.icons, a.lib.options.disable_fade) {
            a.message = e;
        }
        a
    }
    #[cfg(windows)]
    fn retry_playback(&mut self) {
        let wait = (3u64 << self.retries.min(5)).min(60);
        self.retries = self.retries.saturating_add(1);
        self.restore_at
            .get_or_insert(Instant::now() + Duration::from_secs(wait));
    }
    fn restore(&mut self) {
        #[cfg(target_os = "linux")]
        if gnome::session()
            && let Some(saved) = self.lib.pending_gnome.clone()
        {
            // Only an explicit Apply can install or re-enable the extension.
            if let Err(error) = self.start(self.screen, saved, false, false) {
                self.message = error;
            }
            return;
        }
        let mut errors = vec![];
        for i in 0..self.displays.len() {
            let key = &self.displays[i].id;
            if self.playing.contains_key(key) {
                continue;
            }
            if let Some(saved) = self.lib.displays[key].applied.clone()
                && let Err(e) = self.start(i, saved, false, false)
            {
                errors.push(format!("Display {}: {e}", i + 1));
            }
        }
        #[cfg(windows)]
        if errors.is_empty() {
            self.restore_at = None;
        } else if self.lib.options.recover {
            self.retry_playback();
        }
        if !errors.is_empty() {
            self.message = errors.join(" | ");
        }
    }
    fn event(&self, level: usize, message: &str) {
        use std::io::Write;
        if self.lib.options.log < level {
            return;
        }
        let file = data_dir().join("playback.log");
        let append = file.metadata().is_ok_and(|m| m.len() < 1_048_576);
        if let Ok(mut f) = fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(append)
            .truncate(!append)
            .open(file)
        {
            let _ = writeln!(f, "{}  {}", chrono::Local::now().format("%F %T"), message);
        }
    }
    fn stop(&mut self, key: &str) {
        self.event(2, "Stopped wallpaper");
        self.playing.remove(key);
        if let Some(prof) = self.lib.displays.get_mut(key) {
            prof.applied = None;
        }
        self.persist();
    }
    fn persist(&mut self) {
        let temp = self.config.with_extension("json.tmp");
        if let Err(e) = fs::write(&temp, serde_json::to_vec_pretty(&self.lib).unwrap())
            .and_then(|_| fs::rename(&temp, &self.config))
        {
            self.message = e.to_string();
        }
    }
    fn refresh(&mut self) {
        let displays = self.snapshot();
        self.apply_layout(displays);
    }
    fn snapshot(&mut self) -> Vec<display::Display> {
        #[allow(unused_mut)]
        let mut displays = display::discover();
        #[cfg(windows)]
        for d in &mut displays {
            if let Some(stable) = display::monitor_key(&d.id) {
                if !self.lib.displays.contains_key(&stable)
                    && let Some(old) = self.lib.displays.remove(&d.id)
                {
                    self.lib.displays.insert(stable.clone(), old);
                }
                d.id = stable;
            }
        }
        displays
    }
    fn apply_layout(&mut self, displays: Vec<display::Display>) {
        let id = self.displays.get(self.screen).map(|d| d.id.clone());
        retain_players(&mut self.playing, &self.displays, &displays);
        self.displays = displays;
        self.screen = self
            .displays
            .iter()
            .position(|d| Some(&d.id) == id.as_ref())
            .unwrap_or(0);
        for d in &self.displays {
            self.lib
                .displays
                .entry(d.id.clone())
                .or_insert_with(|| Profile {
                    choice: self.paths[0].clone(),
                    applied: None,
                    queue: self.lib.queue.clone(),
                    minutes: self.lib.minutes,
                    settings: self.lib.settings.clone(),
                });
        }
        self.switch(self.screen);
    }
    fn key(&self) -> String {
        self.displays[self.screen].id.clone()
    }
    fn profile(&self) -> &Profile {
        &self.lib.displays[&self.displays[self.screen].id]
    }
    fn switch(&mut self, i: usize) {
        self.screen = i;

        self.select(self.profile().choice.clone());
    }
    fn read(&self, p: &PathBuf) -> Result<Arc<Clip>, String> {
        if let Some(a) = self.playing.values().find(|a| a.path == *p) {
            return Ok(a.clip.clone());
        }
        Clip::read(p).map(Arc::new)
    }
    fn select(&mut self, p: PathBuf) {
        self.message.clear();
        self.preview = None;
        self.clip = None;
        let key = self.key();
        if let Some(prof) = self.lib.displays.get_mut(&key) {
            prof.choice = p.clone();
        }
        if self.background {
            return;
        }
        match self.read(&p) {
            Ok(c) => self.clip = Some(c),
            Err(e) => self.message = e,
        }
    }
    fn import(&mut self, ctx: &Context, files: Vec<PathBuf>) {
        let mut last = None;
        for p in files {
            if !p.is_file() || !bridge::is_project(&p) && !TYPES.contains(&ext(&p).as_str()) {
                self.message = "Unsupported file".into();
                continue;
            }
            if !self.paths.contains(&p) {
                self.covers.push(thumb(ctx, &p));
                self.paths.push(p.clone());
                self.lib.imports.push(p.clone());
            }
            last = Some(p);
        }
        if let Some(p) = last {
            self.select(p);
            self.search.clear();
            self.tab = Tab::Library;
            self.persist();
        }
    }
    fn play(&mut self, i: usize, p: PathBuf, rotating: bool) -> Result<(), String> {
        let settings = self.lib.displays[&self.displays[i].id].settings.clone();
        self.start(i, Assignment { path: p, settings }, rotating, !rotating)
    }
    fn start(
        &mut self,
        i: usize,
        saved: Assignment,
        rotating: bool,
        _explicit_apply: bool,
    ) -> Result<(), String> {
        let display = self.displays[i].clone();
        let key = display.id.clone();
        let p = saved.path.clone();
        let clip = if i == self.screen && self.profile().choice == p && self.clip.is_some() {
            self.clip.clone().unwrap()
        } else {
            self.read(&p)?
        };
        #[cfg(target_os = "linux")]
        if _explicit_apply
            && gnome::session()
            && !gnome::listening()
            && gnome::setup()? == gnome::Setup::NextLogin
        {
            self.lib.pending_gnome = Some(saved);
            self.message = gnome::WAITING.into();
            self.persist();
            return Ok(());
        }
        let mut playback = saved.settings.clone();
        playback.options = self.lib.options.clone();
        let desktop = Player::start(p.clone(), playback, clip.clone(), display)
            .inspect_err(|e| self.event(1, e))?;
        #[cfg(target_os = "linux")]
        if gnome::session() {
            self.lib.pending_gnome = None;
        }
        self.event(2, &format!("Started display {} · {}", i + 1, ext(&p)));
        self.playing.insert(
            key.clone(),
            Active {
                texture: None,
                desktop,
                path: p.clone(),
                clip,
                since: Instant::now(),
                rotating,
            },
        );
        if let Some(prof) = self.lib.displays.get_mut(&key) {
            prof.settings = saved.settings.clone();
            prof.applied = Some(saved);
            prof.choice = p.clone();
        }
        if i == self.screen {
            self.select(p);
        }
        self.persist();
        Ok(())
    }
    fn advance(&mut self, i: usize, next: bool) {
        let key = self.displays[i].id.clone();
        let q = &self.lib.displays[&key].queue;
        if q.is_empty() {
            self.stop(&key);
            return;
        }
        let idx = if next {
            self.playing
                .get(&key)
                .and_then(|a| q.iter().position(|p| p == &a.path))
                .map_or(0, |j| (j + 1) % q.len())
        } else {
            0
        };
        if let Err(e) = self.play(i, q[idx].clone(), true) {
            if let Some(a) = self.playing.get_mut(&key) {
                a.rotating = false;
            }
            self.message = e;
        }
    }
    fn tick(&mut self, ctx: &Context) {
        if !self.playing.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(300));
        }
        for i in 0..self.displays.len() {
            let key = self.displays[i].id.clone();
            if let Some(a) = self.playing.get_mut(&key) {
                #[cfg(windows)]
                if let Some(note) = a.desktop.feed.lock().unwrap().notice.take() {
                    self.message = note;
                }
                if !self.background && i == self.screen && a.desktop.feed.lock().unwrap().native {
                    let mut feed = a.desktop.feed.lock().unwrap();
                    feed.pointer = None;
                    if let Some(frame) = feed.latest.take() {
                        if let Some(t) = &mut a.texture {
                            t.set(frame, TextureOptions::LINEAR);
                        } else {
                            a.texture =
                                Some(ctx.load_texture("running", frame, TextureOptions::LINEAR));
                        }
                    }
                }
                if let Err(e) = a.desktop.check() {
                    self.event(1, &e);
                    self.message = format!("Display {} · {e}", i + 1);
                    self.playing.remove(&key);
                    #[cfg(windows)]
                    if self.lib.options.recover {
                        self.retry_playback();
                    }
                } else if a.rotating
                    && !a.desktop.feed.lock().unwrap().paused
                    && a.since.elapsed().as_secs() >= 60 * self.lib.displays[&key].minutes as u64
                {
                    self.advance(i, true);
                }
            }
        }
        if !self.background
            && matches!(self.tab, Tab::Library | Tab::Playlist)
            && let Some(clip) = &self.clip
        {
            let i = clip.index(self.profile().settings.speed);
            if clip.animated() {
                ctx.request_repaint_after(Duration::from_millis(40));
            }
            if self.preview.as_ref().is_none_or(|p| p.0 != i)
                && let Some(pixels) = clip.preview(i)
            {
                if let Some((idx, tex)) = &mut self.preview {
                    *idx = i;
                    tex.set(pixels, TextureOptions::LINEAR);
                } else {
                    self.preview =
                        Some((i, ctx.load_texture("live", pixels, TextureOptions::LINEAR)));
                }
            }
        }
    }
    fn title(&self, p: &PathBuf) -> String {
        self.lib.titles.get(p).cloned().unwrap_or_else(|| name(p))
    }
    fn scan(&mut self, ctx: &Context) {
        self.reload_workshop(ctx, workshop::steam());
        self.message.clear();
    }
    fn reload_workshop(&mut self, ctx: &Context, steam: workshop::Steam) {
        let selected = self.items.get(self.work).map(|i| i.id.clone());
        self.steam = steam;
        let mut extra = self.lib.roots.clone();
        extra.push(workshop::local_root());
        extra.extend(workshop::portable());
        self.items = workshop::scan_roots(&self.steam.libraries, &extra);
        self.posters = self
            .items
            .iter()
            .map(|i| i.preview.as_ref().and_then(|p| thumb(ctx, p)))
            .collect();
        self.work = self
            .items
            .iter()
            .position(|i| Some(&i.id) == selected.as_ref())
            .unwrap_or(0);
    }
    #[cfg(target_os = "linux")]
    fn gnome_actions(&mut self, ui: &mut Ui, path: &PathBuf) {
        if !gnome::session() {
            return;
        }
        if self.lib.pending_gnome.is_none() && !gnome::listening() {
            ui.small("Apply installs and enables Caerascape Desktop for your GNOME account. First use may require signing out once.");
        }
        if !video(path)
            && ui
                .button("Set still wallpaper")
                .on_hover_text(
                    "Use the first frame on all displays without enabling the extension.",
                )
                .clicked()
        {
            let result = self
                .read(path)
                .and_then(|clip| gnome::still(path, &clip, &self.profile().settings));
            if result.is_ok() {
                self.lib.pending_gnome = None;
                self.stop(&self.key());
            }
            self.message = result.unwrap_or_else(|e| e);
        }
    }
    fn displays_ui(&mut self, ui: &mut Ui) {
        let mut idx = self.screen;
        ui.horizontal(|ui| {
            ComboBox::from_id_salt("display")
                .width(ui.available_width() - 80.)
                .selected_text(self.displays[idx].label(idx))
                .show_ui(ui, |ui| {
                    for (i, d) in self.displays.iter().enumerate() {
                        ui.selectable_value(&mut idx, i, d.label(i))
                            .on_hover_text(&d.id);
                    }
                });
            if ui.small_button("Refresh").clicked() {
                self.refresh();
                self.restore();
                idx = self.screen;
            }
        });
        if idx != self.screen {
            self.switch(idx);
        }
        let key = self.key();
        #[cfg(target_os = "linux")]
        if gnome::session()
            && let Some(pending) = &self.lib.pending_gnome
        {
            ui.label(format!("Waiting for GNOME · {}", self.title(&pending.path)));
            if ui.small_button("Cancel pending wallpaper").clicked() {
                self.lib.pending_gnome = None;
                self.message.clear();
                self.persist();
            }
        }
        if let Some(a) = self.playing.get(&key) {
            let status = format!(
                "{}  ·  {}",
                if a.desktop.feed.lock().unwrap().paused {
                    "Paused by rule"
                } else if a.rotating {
                    "Playlist"
                } else {
                    "Playing"
                },
                self.title(&a.path)
            );
            ui.horizontal(|ui| {
                if ui.small_button("Stop").clicked() {
                    self.stop(&key);
                }
                ui.add(Label::new(RichText::new(status).color(MINT)).truncate());
            });
        }
        if self.playing.len() > 1 && ui.small_button("Stop all displays").clicked() {
            for id in self.playing.keys().cloned().collect::<Vec<_>>() {
                self.stop(&id);
            }
        }
    }
    fn interaction(&self, ui: &mut Ui, p: &PathBuf) -> bool {
        let Some(active) = self
            .playing
            .get(&self.key())
            .filter(|a| a.path == *p && a.desktop.feed.lock().unwrap().native)
        else {
            return false;
        };
        let w = ui.available_width();
        let (r, resp) = ui.allocate_exact_size(vec2(w, w * 9. / 16.), Sense::click_and_drag());
        if ui.is_rect_visible(r) && !ui.input(|i| i.viewport().minimized.unwrap_or(false)) {
            active.desktop.feed.lock().unwrap().preview_until =
                Some(Instant::now() + Duration::from_millis(240));
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        ui.painter().rect_filled(r, 8, BASE);
        if let Some(t) = &active.texture {
            let flipped = self
                .profile()
                .applied
                .as_ref()
                .is_some_and(|a| a.settings.flip);
            draw_image(ui, r, t, true, flipped);
            if let Some(pos) = resp.hover_pos().or_else(|| resp.interact_pointer_pos()) {
                let mut xy = (pos - r.min) / r.size();
                if flipped {
                    xy.x = 1. - xy.x;
                }
                let down = resp.is_pointer_button_down_on() || resp.clicked();
                active.desktop.feed.lock().unwrap().pointer =
                    Some(((xy.x * 1600.) as i32, (xy.y * 900.) as i32, down));
            }
            if active.desktop.feed.lock().unwrap().paused {
                ui.colored_label(DIM, "Paused by playback rule");
            } else if ext(p) == "pkg" {
                ui.colored_label(MINT, "Live scene preview");
            } else if self.lib.options.pointer {
                ui.colored_label(MINT, "Live   ·   Move or click in the preview");
            }
        } else {
            ui.painter().text(
                r.center(),
                Align2::CENTER_CENTER,
                "Starting live renderer…",
                FontId::proportional(14.),
                DIM,
            );
        }
        true
    }
    fn inspector(&mut self, ui: &mut Ui) {
        self.displays_ui(ui);
        if self.tab == Tab::Workshop {
            self.workshop_panel(ui);
            return;
        }
        let p = self.profile().choice.clone();
        let key = self.key();
        let w = ui.available_width();
        if !self.interaction(ui, &p) {
            let (r, _) = ui.allocate_exact_size(vec2(w, w * 9. / 16.), Sense::hover());
            ui.painter().rect_filled(r, 9, Color32::BLACK);
            if let Some((_, tex)) = &self.preview {
                draw_image(
                    ui,
                    r,
                    tex,
                    self.profile().settings.cover,
                    self.profile().settings.flip,
                );
            } else {
                ui.painter().text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    if video(&p) {
                        "Video"
                    } else {
                        "Preview unavailable"
                    },
                    FontId::proportional(14.),
                    DIM,
                );
            }
        }
        ui.add(Label::new(RichText::new(self.title(&p)).size(21.)).truncate())
            .on_hover_text(p.display().to_string());
        let size = self
            .clip
            .as_ref()
            .and_then(|c| c.get(0))
            .map_or(String::new(), |im| {
                format!("    {} × {}", im.width(), im.height())
            });
        ui.colored_label(DIM, format!("{}{size}", ext(&p).to_uppercase()));
        #[cfg(target_os = "linux")]
        self.gnome_actions(ui, &p);
        self.wallpaper_controls(ui, &p);
        if primary(ui, "Apply to display")
            && let Err(e) = self.play(self.screen, p.clone(), false)
        {
            self.message = e;
        }
        let q = &mut self.lib.displays.get_mut(&key).unwrap().queue;
        let queued = q.contains(&p);
        if ui
            .add_sized(
                [w, 33.],
                Button::new(if queued {
                    "Remove from playlist"
                } else {
                    "Add to playlist"
                }),
            )
            .clicked()
        {
            if queued {
                q.retain(|f| *f != p);
            } else {
                q.push(p.clone());
            }
            self.persist();
        }
        if self.lib.imports.contains(&p)
            && ui
                .small_button("Remove from library")
                .on_hover_text("Keeps the original file")
                .clicked()
        {
            self.lib.imports.retain(|f| *f != p);
            self.lib.titles.remove(&p);
            for prof in self.lib.displays.values_mut() {
                prof.queue.retain(|f| *f != p);
                if prof.choice == p {
                    prof.choice = self.paths[0].clone();
                }
            }
            self.lib.queue.retain(|f| *f != p);
            if let Some(i) = self.paths.iter().position(|f| *f == p) {
                self.paths.remove(i);
                self.covers.remove(i);
            }
            self.select(self.paths[0].clone());
            self.persist();
        }
    }
    fn add_subscriptions(&mut self, input: &str) {
        let ids = workshop::subscription_ids(input);
        if ids.is_empty() {
            self.message =
                "No Workshop links or IDs found. Try copying item links from My subscriptions."
                    .into();
            return;
        }
        let previous = self.lib.workshop_ids.len();
        self.lib.workshop_ids.extend(ids);
        self.message = format!(
            "Added {} Workshop IDs.",
            self.lib.workshop_ids.len() - previous
        );
        self.persist();
    }

    fn subscription_panel(&mut self, ui: &mut Ui) {
        CollapsingHeader::new(format!("Subscriptions ({})", self.lib.workshop_ids.len()))
        .id_salt("subscription-panel")
        .show(ui, |ui| {
            ui.label("Paste item links or IDs, or save each page of My subscriptions as HTML and import it here. Only item IDs are saved.");
            ui.horizontal_wrapped(|ui| {
                ui.add(TextEdit::singleline(&mut self.workshop_input).hint_text("Workshop URL or IDs"));
                if ui.button("Add").clicked() {
                    let input = std::mem::take(&mut self.workshop_input);
                    self.add_subscriptions(&input);
                }
                if ui.button("Import files").clicked() && let Some(files) = rfd::FileDialog::new()
                    .add_filter("Subscription pages or lists", &["htm","html","txt"]).pick_files() {
                    for file in files {
                        match workshop::read_subscriptions(&file) {
                            Ok(input) => self.add_subscriptions(&input),
                            Err(err) => {self.message = err.to_string(); break;}
                        }
                    }
                }
            });
            if self.lib.workshop_ids.is_empty() { return; }
            ui.label("For missing items, copy a download command and paste it into the Steam console. Steam checks access. Removing a link here leaves your subscriptions and files intact.");
            #[cfg(target_os = "linux")]
            if ui.button("Open Steam console").clicked() {
                std::thread::spawn(|| {
                    let _ = std::process::Command::new("xdg-open").arg("steam://open/console").status();
                });
            }
            let available: std::collections::HashSet<u64> = self.items.iter().filter_map(|i| i.id.parse().ok()).collect();
            let mut remove = None;
            ScrollArea::vertical().id_salt("subscriptions").max_height(140.).show(ui, |ui| {
                for &id in &self.lib.workshop_ids {
                    ui.horizontal_wrapped(|ui| {
                        ui.hyperlink_to(id.to_string(),format!("https://steamcommunity.com/sharedfiles/filedetails/?id={id}"));
                        if available.contains(&id) {
                            ui.label("Available locally");
                        } else if ui.button("Copy download command").clicked() {
                            ui.ctx().copy_text(format!("workshop_download_item 431960 {id}"));
                            self.message = "Paste into the Steam console and press Enter.".into();
                        }
                        if ui.small_button("Remove link").clicked() { remove = Some(id); }
                    });
                }
            });
            if let Some(id) = remove {
                self.lib.workshop_ids.remove(&id);
                self.persist();
            }
        });
    }

    fn workshop_panel(&mut self, ui: &mut Ui) {
        let Some(item) = self.items.get(self.work).cloned() else {
            ui.label("Choose Add folder for a local project or import Steam item links under Subscriptions.");
            ui.label("Caerascape Workshop folder");
            ui.small(workshop::local_root().display().to_string());
            if !self.steam.libraries.is_empty() {
                ui.label("Steam folders checked");
            }
            for folder in &self.steam.libraries {
                ui.small(folder.display().to_string());
            }
            return;
        };
        let w = ui.available_width();
        if !self.interaction(ui, item.media.as_ref().unwrap_or(&item.project))
            && let Some(tex) = &self.posters[self.work]
        {
            let (r, _) = ui.allocate_exact_size(vec2(w, w * 0.5625), Sense::hover());
            draw_image(ui, r, tex, true, false);
        }
        ui.label(RichText::new(&item.title).size(19.));
        if item.id.starts_with("local:") {
            ui.colored_label(DIM, &item.kind)
                .on_hover_text(item.project.display().to_string());
        } else {
            ui.colored_label(DIM, format!("{}    ·    {}", item.kind, item.id))
                .on_hover_text(item.project.display().to_string());
            ui.hyperlink_to(
                "View on Steam",
                format!(
                    "https://steamcommunity.com/sharedfiles/filedetails/?id={}",
                    item.id
                ),
            );
        }
        if let Some(path) = item.media.clone() {
            let label = match ext(&path).as_str() {
                "pkg" => "Rust scene renderer",
                "json" => match item.kind.as_str() {
                    "video" => "Original video",
                    "web" if item.id == "3855712186" => "Native interactive stickers",
                    "web" => "Native Spine 4.2",
                    _ => "Native OpenGL scene",
                },
                _ => "Local media",
            };
            ui.colored_label(DIM, label);
            #[cfg(target_os = "linux")]
            if self.lib.options.storage_optimizer && ext(&path) == "pkg" {
                if self.optimizer.is_some() {
                    ui.horizontal(|ui| {ui.spinner(); ui.label("Optimizing storage…");});
                } else if ui.button("Optimize storage")
                    .on_hover_text("Compress this package with Btrfs Zstd. Shared extents may take more space after compression.")
                    .clicked() {
                    self.optimizer = Some(storage::start(path.clone(), item.title.clone(), ui.ctx().clone()));
                }
            }
            #[cfg(target_os = "linux")]
            self.gnome_actions(ui, &path);
            self.wallpaper_controls(ui, &path);
            if primary(ui, "Apply to display") {
                self.lib.titles.insert(path.clone(), item.title.clone());
                if !self.paths.contains(&path) {
                    self.covers.push(thumb(ui.ctx(), &path));
                    self.paths.push(path.clone());
                    self.lib.imports.push(path.clone());
                }
                if let Err(e) = self.play(self.screen, path, false) {
                    self.message = e;
                }
            } else if ui.button("+ Add to playlist").clicked() {
                let key = self.key();
                let queue = &mut self.lib.displays.get_mut(&key).unwrap().queue;
                if !queue.contains(&path) {
                    queue.push(path.clone());
                }
                if !self.paths.contains(&path) {
                    self.paths.push(path.clone());
                    self.covers.push(thumb(ui.ctx(), &path));
                    self.lib.imports.push(path.clone());
                }
                self.lib.titles.insert(path, item.title.clone());
                self.persist();
                self.message = "Added to this display’s playlist.".into();
            } else if ui.button("Open in library").clicked() {
                self.lib.titles.insert(path.clone(), item.title.clone());
                self.import(ui.ctx(), vec![path]);
            }
        } else {
            ui.colored_label(DIM, "No playable source in this folder.");
        }
    }
    fn gallery(&mut self, ui: &mut Ui) {
        let workshop = self.tab == Tab::Workshop;
        let playlist = self.tab == Tab::Playlist;
        if workshop {
            let now = Instant::now();
            if now >= self.check_steam {
                self.check_steam = now + Duration::from_secs(5);
                let steam = workshop::steam();
                if steam != self.steam {
                    self.reload_workshop(ui.ctx(), steam);
                }
            }
            ui.ctx()
                .request_repaint_after(self.check_steam.saturating_duration_since(now));
        }
        let total = if workshop {
            self.items.len()
        } else if playlist {
            self.profile().queue.len()
        } else {
            self.paths.len()
        };
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(if workshop {
                    "Installed items"
                } else if playlist {
                    "Playlist"
                } else {
                    "Wallpapers"
                })
                .size(23.),
            );
            ui.colored_label(DIM, total.to_string());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add(
                    TextEdit::singleline(&mut self.search)
                        .desired_width(155.)
                        .hint_text("Search")
                        .margin(8),
                );
            });
        });
        if workshop {
            ui.horizontal_wrapped(|ui| {
                ui.hyperlink_to("Browse Steam Workshop", workshop::URL);
                ui.hyperlink_to("My subscriptions", workshop::SUBSCRIPTIONS);
                if ui.button("Rescan").clicked() {
                    self.scan(ui.ctx());
                }
                if ui.button("Add folder").clicked()
                    && let Some(dir) = rfd::FileDialog::new().pick_folder()
                {
                    if let Some(p) = workshop::root(&dir) {
                        if !self.lib.roots.contains(&p) {
                            self.lib.roots.push(p);
                            self.persist();
                        }
                        self.scan(ui.ctx());
                    } else {
                        self.message =
                            "Choose a project folder containing project.json, a collection or a Steam library.".into();
                    }
                }
            });
            self.subscription_panel(ui);
        }
        if playlist {
            let key = self.key();
            self.playlist_tools(ui);
            ui.horizontal_wrapped(|ui| {
                ui.label("Change every");
                if ui
                    .add(
                        DragValue::new(&mut self.lib.displays.get_mut(&key).unwrap().minutes)
                            .range(1..=1440)
                            .suffix(" min"),
                    )
                    .changed()
                {
                    self.persist();
                }
                if ui.add_enabled(total > 0, Button::new("Play")).clicked() {
                    self.advance(self.screen, false);
                }
                if ui.add_enabled(total > 0, Button::new("Next")).clicked() {
                    self.advance(self.screen, true);
                }
            });
        }
        // A manual rescan can remove items after the header was drawn.
        let mut ids: Vec<usize> = if workshop {
            (0..self.items.len()).collect()
        } else if playlist {
            self.profile()
                .queue
                .iter()
                .filter_map(|p| self.paths.iter().position(|f| f == p))
                .collect()
        } else {
            (0..total).collect()
        };
        let title = |i: usize| {
            if workshop {
                self.items[i].title.clone()
            } else {
                self.title(&self.paths[i])
            }
        };
        let search = self.search.to_lowercase();
        ids.retain(|&i| title(i).to_lowercase().contains(&search));
        if ids.is_empty() {
            ui.colored_label(
                DIM,
                if !search.is_empty() {
                    "No matches."
                } else if workshop {
                    "Add a local wallpaper project or import subscriptions."
                } else {
                    "Add wallpapers from the library to this display’s playlist."
                },
            );
        }
        let mut clicked = None;
        ScrollArea::vertical()
            .id_salt((workshop, playlist))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let cols = ((ui.available_width() / 216.) as usize).clamp(2, 6);
                let w = (ui.available_width() - 14. * (cols - 1) as f32 - 2.) / cols as f32;
                for row in ids.chunks(cols) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 14.;
                        for &i in row {
                            let selected = if workshop {
                                i == self.work
                            } else {
                                self.profile().choice == self.paths[i]
                            };
                            let tex = if workshop {
                                &self.posters[i]
                            } else {
                                &self.covers[i]
                            };
                            let (r, response) =
                                ui.allocate_exact_size(vec2(w, w * 0.61 + 33.), Sense::click());
                            let paint = ui.painter();
                            let mut pic = r;
                            pic.max.y -= 33.;
                            if let Some(tex) = tex {
                                draw_image(ui, pic, tex, true, false);
                            } else {
                                paint.rect_filled(pic, 9, TILE);
                                paint.text(
                                    pic.center(),
                                    Align2::CENTER_CENTER,
                                    if !workshop && video(&self.paths[i]) {
                                        "Video"
                                    } else {
                                        "No preview"
                                    },
                                    FontId::proportional(14.),
                                    DIM,
                                );
                            }
                            if selected || response.hovered() {
                                paint.rect_stroke(
                                    pic,
                                    9,
                                    Stroke::new(2_f32, if selected { MINT } else { DIM }),
                                    StrokeKind::Inside,
                                );
                            }
                            let text = title(i);
                            paint.with_clip_rect(r.intersect(ui.clip_rect())).text(
                                pos2(r.left() + 1., r.bottom() - 16.),
                                Align2::LEFT_CENTER,
                                &text,
                                FontId::proportional(14.),
                                if selected {
                                    MINT
                                } else {
                                    Color32::from_gray(218)
                                },
                            );
                            if response
                                .on_hover_text(text)
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .clicked()
                            {
                                clicked = Some(i);
                            }
                        }
                    });
                }
            });
        if let Some(i) = clicked {
            if workshop {
                self.work = i;
            } else {
                self.select(self.paths[i].clone());
                self.persist();
            }
        }
    }
}
fn primary(ui: &mut Ui, label: &str) -> bool {
    ui.add_sized(
        [ui.available_width(), 39.],
        Button::new(RichText::new(label).color(BASE).strong()).fill(MINT),
    )
    .clicked()
}
fn draw_image(ui: &Ui, mut r: Rect, t: &TextureHandle, cover: bool, flip: bool) {
    let mut uv = Rect::from_min_max(Pos2::ZERO, pos2(1., 1.));
    let q = t.aspect_ratio() / r.aspect_ratio();
    if cover {
        uv = Rect::from_center_size(uv.center(), vec2((1. / q).min(1.), q.min(1.)));
    } else {
        r = Rect::from_center_size(
            r.center(),
            vec2(r.width() * q.min(1.), r.height() * (1. / q).min(1.)),
        );
    }
    if flip {
        std::mem::swap(&mut uv.min.x, &mut uv.max.x);
    }
    Image::new(t).uv(uv).corner_radius(9).paint_at(ui, r);
}
fn panel(color: Color32, n: i8) -> Frame {
    Frame::new().fill(color).inner_margin(n)
}

impl App {
    fn maintain(&mut self, ctx: &Context) {
        #[cfg(not(windows))]
        let _ = ctx;
        #[cfg(windows)]
        {
            let now = Instant::now();
            if let Some(rebuild) = tray::take_refresh() {
                self.rebuild_hosts |= rebuild;
                self.scan_at = now + Duration::from_millis(900);
                self.retries = 0;
                self.restore_at = Some(self.scan_at);
            }
            if now >= self.scan_at || self.restore_at.is_some_and(|t| now >= t) {
                self.scan_at = now + Duration::from_secs(5);
                if policy::ASLEEP.load(std::sync::atomic::Ordering::Relaxed) {
                    self.restore_at = Some(self.scan_at);
                } else {
                    let next = self.snapshot();
                    // During sign-in and driver reconfiguration Windows may
                    // temporarily return no desktops or anonymous outputs.
                    let incomplete = next.iter().any(|d| {
                        d.id == "ALL"
                            || (d.id.starts_with(r"\\.\DISPLAY")
                                && self
                                    .lib
                                    .displays
                                    .keys()
                                    .any(|k| k.starts_with(r"\\?\DISPLAY#")))
                    });
                    if incomplete && (next[0].id == "ALL" || self.retries < 3) {
                        self.retries = self.retries.saturating_add(1);
                        self.restore_at = Some(now + Duration::from_secs(1));
                    } else {
                        let changed = next != self.displays;
                        let rebuild = std::mem::take(&mut self.rebuild_hosts);
                        if rebuild {
                            self.playing.clear();
                        }
                        if changed {
                            self.retries = 0;
                            self.apply_layout(next);
                        }
                        if changed || rebuild || self.restore_at.is_some_and(|t| now >= t) {
                            self.restore_at = None;
                            if (changed || rebuild)
                                && let Err(e) = self
                                    .shell
                                    .set(self.lib.options.icons, self.lib.options.disable_fade)
                            {
                                self.message = e;
                            }
                            self.restore();
                        } else if self.restore_at.is_none() {
                            self.retries = 0;
                        }
                    }
                }
            }
            let next = self.restore_at.unwrap_or(self.scan_at).min(self.scan_at);
            ctx.request_repaint_after(next.saturating_duration_since(Instant::now()));
        }
    }
    #[cfg(windows)]
    fn attach(&mut self, cc: &eframe::CreationContext<'_>) {
        let ctx = &cc.egui_ctx;
        if self.tray.as_ref().is_some_and(|t| !t.attach(cc)) {
            self.tray = None;
        }
        if self.background {
            self.background = false;
            Self::style(ctx);
            self.appearance(ctx);
            self.covers = self.paths.iter().map(|p| thumb(ctx, p)).collect();
            let note = std::mem::take(&mut self.message);
            self.scan(ctx);
            self.switch(self.screen);
            self.work = self
                .items
                .iter()
                .position(|i| i.media.as_ref() == Some(&self.profile().choice))
                .unwrap_or(0);
            if !note.is_empty() {
                self.message = note;
            }
        }
    }
}
impl eframe::App for App {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.maintain(ctx);
        #[cfg(target_os = "linux")]
        if let Some(job) = &self.optimizer {
            use std::sync::mpsc::TryRecvError;
            match job.try_recv() {
                Err(TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(250)),
                result => {
                    self.optimizer = None;
                    self.message =
                        result.unwrap_or_else(|_| "Storage optimization interrupted.".into());
                }
            }
        }
        #[cfg(windows)]
        {
            let previous = self.background;
            self.background = self.tray.is_some() && tray::hidden();
            if previous && !self.background && self.clip.is_none() {
                self.switch(self.screen);
            }
            if self.background && !previous {
                self.preview = None;
                for a in self.playing.values_mut() {
                    a.texture = None;
                    let mut feed = a.desktop.feed.lock().unwrap();
                    feed.pointer = None;
                    feed.latest = None;
                    feed.preview_until = None;
                }
            }
            if self.background {
                self.tick(ctx);
                return;
            }
        }
        if self.lib.options.shortcut
            && self.dialog.is_none()
            && ctx.input_mut(|i| {
                i.consume_key(
                    Modifiers::CTRL,
                    [Key::Comma, Key::Period, Key::F10][self.lib.options.hotkey.min(2)],
                )
            })
        {
            self.dialog = Some(preferences::Dialog::new(self.lib.options.clone()));
        }
        let bg = match self.lib.options.theme {
            1 => Color32::from_rgb(8, 16, 29),
            2 => Color32::from_gray(43),
            _ => BASE,
        };
        let dropped = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect::<Vec<_>>()
        });
        if !dropped.is_empty() {
            self.import(ctx, dropped);
        }
        self.tick(ctx);
        TopBottomPanel::top("bar")
            .frame(panel(bg, 18))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(28., 28.), Sense::hover());
                    ui.painter().circle_filled(r.center(), 13., MINT);
                    for y in [0., 5.] {
                        ui.painter().line_segment(
                            [
                                r.center() + vec2(-14., y + 5.),
                                r.center() + vec2(14., y - 3.),
                            ],
                            Stroke::new(2.5_f32, BASE),
                        );
                    }
                    ui.label(RichText::new("Caerascape").size(21.));
                    ui.add_space(18.);
                    for (tab, label) in [
                        (Tab::Library, "Library"),
                        (Tab::Playlist, "Playlist"),
                        (Tab::Workshop, "Workshop"),
                    ] {
                        if ui.selectable_label(self.tab == tab, label).clicked() {
                            self.tab = tab;
                            self.search.clear();
                            self.message.clear();
                            if tab == Tab::Workshop {
                                self.scan(ctx);
                            }
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Settings").clicked() {
                            self.dialog = Some(preferences::Dialog::new(self.lib.options.clone()));
                        }
                        if ui.button("Open wallpaper").clicked()
                            && let Some(files) = rfd::FileDialog::new()
                                .add_filter("Wallpapers", TYPES)
                                .pick_files()
                        {
                            self.import(ctx, files);
                        }
                        if !self.playing.is_empty() && ui.available_width() > 86. {
                            ui.colored_label(MINT, format!("{} active", self.playing.len()));
                        }
                    });
                });
            });
        if !self.message.is_empty() {
            TopBottomPanel::bottom("notice")
                .frame(panel(TILE, 10))
                .show(ctx, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if ui.small_button("Dismiss").clicked() {
                            self.message.clear();
                        }
                        ui.label(&self.message);
                    });
                });
        }
        SidePanel::right("right")
            .exact_width(326.)
            .resizable(false)
            .frame(panel(PANEL, 20))
            .show(ctx, |ui| {
                ScrollArea::vertical().show(ui, |ui| self.inspector(ui));
            });
        CentralPanel::default()
            .frame(panel(bg, 22))
            .show(ctx, |ui| self.gallery(ui));
        self.preferences(ctx);
    }
}
// On upgrade, preserve the original library and references to custom designs.
// The portable collection is resolved against the current executable in App::new.
fn migrate_library(dir: &std::path::Path) -> Result<(), Box<dyn std::error::Error>> {
    let config = dir.join("library.json");
    if config.try_exists()? {
        return Ok(());
    }
    let old = dir.with_file_name("Driftwall").join("library.json");
    if !old.try_exists()? {
        return Ok(());
    }
    let data = fs::read(old)?;
    serde_json::from_slice::<Library>(&data)?;
    fs::create_dir_all(dir)?;
    let temp = dir.join(format!("library-{}.tmp", std::process::id()));
    fs::write(&temp, data)?;
    let result = fs::hard_link(&temp, &config);
    let _ = fs::remove_file(temp);
    match result {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => Err(e.into()),
        _ => Ok(()),
    }
}

#[test]
fn upgrade_keeps_original_and_never_replaces_current_settings() {
    let root = std::env::temp_dir().join(format!("caerascape-migration-{}", std::process::id()));
    let old = root.join("Driftwall");
    let new = root.join("Caerascape");
    fs::create_dir_all(&old).unwrap();
    let data = br#"{"minutes":27,"imports":["custom.gif"],"options":{"loopback":true}}"#;
    fs::write(old.join("library.json"), data).unwrap();
    migrate_library(&new).unwrap();
    assert_eq!(fs::read(new.join("library.json")).unwrap(), data);
    fs::write(new.join("library.json"), "{}").unwrap();
    migrate_library(&new).unwrap();
    assert_eq!(fs::read(new.join("library.json")).unwrap(), b"{}");
    assert_eq!(fs::read(old.join("library.json")).unwrap(), data);
    for d in [new, old] {
        fs::remove_file(d.join("library.json")).unwrap();
        fs::remove_dir(d).unwrap();
    }
    fs::remove_dir(root).unwrap();
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(target_os = "linux")]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--setup-gnome")) {
        match gnome::setup()? {
            gnome::Setup::Ready => println!("Caerascape Desktop is active."),
            gnome::Setup::NextLogin => {
                println!("Caerascape Desktop enabled. Sign out and back in once to load it.")
            }
        }
        return Ok(());
    }
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--engine-status")) {
        let lib: Library = match fs::read(data_dir().join("library.json")) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Library::default(),
            Err(e) => return Err(e.into()),
        };
        println!("{}", lib.engine_report().text());
        return Ok(());
    }
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--workshop-status")) {
        let steam = workshop::steam();
        for folder in &steam.libraries {
            println!(
                "{} ({})",
                folder.display(),
                if folder.is_dir() { "found" } else { "missing" }
            );
        }
        let local = workshop::local_root();
        let projects = workshop::scan_roots(&[], std::slice::from_ref(&local));
        println!("{} local projects in {}", projects.len(), local.display());
        let items = workshop::scan_roots(&steam.libraries, &[]);
        println!("{} downloaded Steam wallpapers", items.len());
        if items.is_empty() {
            println!("No Steam downloads found. Local projects are supported independently.");
        }
        return Ok(());
    }
    #[cfg(windows)]
    {
        let arg = std::env::args().nth(1);
        if tray::activate_existing(arg.as_deref() == Some("--tray")) {
            return Ok(());
        }
    }
    #[cfg(target_os = "linux")]
    match std::env::args().nth(1).as_deref() {
        Some("--enable-autostart") => {
            startup::set_enabled(true)?;
            println!("Caerascape will restore saved wallpapers at sign-in.");
            return Ok(());
        }
        Some("--disable-autostart") => {
            startup::set_enabled(false)?;
            println!("Caerascape sign-in startup disabled.");
            return Ok(());
        }
        _ => {}
    }
    let dir = data_dir();
    migrate_library(&dir)?;
    if let Err(err) = fs::create_dir_all(workshop::local_root()) {
        eprintln!("Could not create the local Workshop folder: {err}");
    }
    let paths = install(&dir)?;
    #[cfg(target_os = "linux")]
    if std::env::args().nth(1).as_deref() == Some("--background") {
        startup::background(paths)?;
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    let ownership = startup::manager(&dir)?;
    #[cfg(windows)]
    let prior = {
        let tray = tray::Tray::new();
        if std::env::args().nth(1).as_deref() == Some("--tray") && tray.is_some() {
            let ctx = Context::default();
            let mut app = App::new(&ctx, paths.clone(), true, tray);
            while app.tray.as_ref().unwrap().wait() {
                app.maintain(&ctx);
                app.tick(&ctx);
            }
            if app.tray.as_ref().unwrap().quitting() {
                return Ok(());
            }
            Ok(app)
        } else {
            Err(tray)
        }
    };
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_inner_size([1160., 770.])
            .with_min_inner_size([930., 600.])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native(
        "Caerascape",
        options,
        Box::new(move |cc| {
            #[cfg(windows)]
            {
                let mut app =
                    prior.unwrap_or_else(|tray| App::new(&cc.egui_ctx, paths, false, tray));
                app.attach(cc);
                Ok(Box::new(app))
            }
            #[cfg(not(windows))]
            {
                Ok(Box::new(App::new(&cc.egui_ctx, paths, false)))
            }
        }),
    )?;
    #[cfg(target_os = "linux")]
    {
        drop(ownership);
        startup::resume_after_close()?;
    }
    Ok(())
}

#[cfg(all(test, windows))]
#[test]
#[ignore = "uses two connected Windows monitors and hidden wallpaper windows"]
fn monitor_recovery() {
    let folder = std::env::temp_dir().join(format!("caerascape-displays-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let cfg = folder.join("library.json");
    let ctx = Context::default();
    let paths: Vec<_> = ["left.png", "right.png"]
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let path = folder.join(n);
            image::RgbaImage::from_pixel(8, 8, image::Rgba([i as u8, 100, 150, 255]))
                .save(&path)
                .unwrap();
            path
        })
        .collect();
    let open = || App::from_config(&ctx, paths.clone(), true, cfg.clone(), None);
    let mut app = open();
    let screens = app.displays.clone();
    assert_eq!(screens.len(), 2);
    let left = &screens[0].id;
    let right = &screens[1].id;
    assert!(left.starts_with(r"\\?\DISPLAY#") && right.starts_with(r"\\?\DISPLAY#"));
    assert_ne!(left, right);
    for (i, d) in screens.iter().enumerate() {
        app.lib.displays.get_mut(&d.id).unwrap().applied = Some(Assignment {
            path: paths[i].clone(),
            settings: Settings::default(),
        });
    }
    app.persist();
    drop(app);
    let mut app = open();
    assert_eq!(app.playing[left].path, paths[0]);
    assert_eq!(app.playing[right].path, paths[1]);
    let before = app.playing[left].since;
    app.apply_layout(vec![screens[0].clone()]);
    app.restore();
    assert_eq!(app.playing.len(), 1);
    assert_eq!(app.playing[left].since, before);
    assert_eq!(
        app.lib.displays[right].applied.as_ref().unwrap().path,
        paths[1]
    );
    // No WM_DISPLAYCHANGE: a periodic scan still detects the returning monitor.
    app.scan_at = Instant::now();
    app.maintain(&ctx);
    assert_eq!(app.playing[left].since, before);
    assert_eq!(app.playing[right].path, paths[1]);
    let mut moved = screens.clone();
    moved[1].x = -1920;
    app.apply_layout(moved);
    assert!(!app.playing.contains_key(right));
    assert_eq!(app.playing[left].since, before);
    app.apply_layout(screens.clone());
    app.restore();
    tray::simulate_resume();
    app.maintain(&ctx);
    assert!(app.rebuild_hosts);
    app.scan_at = Instant::now();
    app.maintain(&ctx);
    assert!(app.playing[left].since > before);
    assert_eq!(app.playing[right].path, paths[1]);
    app.stop(right);
    app.apply_layout(vec![screens[0].clone()]);
    app.scan_at = Instant::now();
    app.maintain(&ctx);
    assert!(!app.playing.contains_key(right));
    app.playing.remove(left);
    let delayed = folder.join("delayed.png");
    app.lib
        .displays
        .get_mut(left)
        .unwrap()
        .applied
        .as_mut()
        .unwrap()
        .path = delayed.clone();
    for _ in 0..8 {
        app.restore_at = Some(Instant::now());
        app.maintain(&ctx);
        assert!(app.restore_at.is_some());
    }
    fs::copy(&paths[0], &delayed).unwrap();
    app.restore_at = Some(Instant::now());
    app.maintain(&ctx);
    assert_eq!(app.playing[left].path, delayed);
    assert!(app.restore_at.is_none());
    drop(app);
    for path in paths.iter().chain([&cfg, &delayed]) {
        fs::remove_file(path).unwrap();
    }
    fs::remove_dir(folder).unwrap();
}
