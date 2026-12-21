use super::*;
#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Options {
    #[serde(skip)]
    pub props: serde_json::Value,
    #[serde(skip)]
    pub canvas: (i32, i32),
    pub storage_optimizer: bool,
    pub win_decoder: bool,
    pub vram_guard: bool,
    pub pause_covered: bool,
    pub loopback: bool,
    pub aa: bool,
    pub restart: bool,
    pub reload: bool,
    pub season: bool,
    pub ui_quality: usize,
    pub hotkey: usize,
    pub log: usize,
    pub media: bool,
    pub icons: u32,
    pub win_color: usize,
    pub background: bool,
    pub lock_image: bool,
    pub guard_slide: bool,
    pub disable_fade: bool,
    pub windows_display: String,
    pub switch_resume: bool,
    pub shadow: usize,
    pub occlusion: usize,
    pub volume_light: usize,
    pub soft: bool,
    pub strength: u32,
    pub light_x: u32,
    pub light_y: u32,
    pub relief: u32,
    pub force_cast: bool,
    pub other_audio: usize,
    pub blocklist: String,
    pub fps: u32,
    pub post: bool,
    pub texture: usize,
    pub smooth: bool,
    pub audio: bool,
    pub volume: u32,
    pub level: u32,
    pub threshold: u32,
    pub rules: [usize; 5],
    pub apps: Vec<(String, usize)>,
    pub timer: bool,
    pub priority: usize,
    pub accent: [u8; 3],
    pub theme: usize,
    pub animations: bool,
    pub duration: u32,
    pub shortcut: bool,
    pub cache: bool,
    pub hw: bool,
    pub recover: bool,
    pub pause_resume: bool,
    pub pointer: bool,
    pub particles: bool,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            props: Default::default(),
            canvas: (1920, 1080),
            storage_optimizer: false,
            win_decoder: false,
            vram_guard: false,
            pause_covered: false,
            loopback: false,
            aa: false,
            restart: false,
            reload: true,
            season: false,
            ui_quality: 1,
            hotkey: 0,
            log: 1,
            media: true,
            icons: 100,
            win_color: 0,
            background: false,
            lock_image: false,
            guard_slide: true,
            disable_fade: false,
            windows_display: String::new(),
            switch_resume: true,
            shadow: 0,
            occlusion: 0,
            volume_light: 0,
            soft: false,
            strength: 65,
            light_x: 72,
            light_y: 16,
            relief: 0,
            force_cast: false,
            other_audio: 0,
            blocklist: String::new(),
            fps: 15,
            post: true,
            texture: 0,
            smooth: false,
            audio: true,
            volume: 100,
            level: 50,
            threshold: 0,
            rules: [0, 1, 1, 3, 0],
            apps: vec![],
            timer: true,
            priority: 1,
            accent: [90, 161, 221],
            theme: 0,
            animations: true,
            duration: 1000,
            shortcut: true,
            cache: false,
            hw: true,
            recover: true,
            pause_resume: false,
            pointer: true,
            particles: true,
        }
    }
}
thread_local! {pub static CURRENT:std::cell::RefCell<Options>=Default::default();}
pub struct Dialog {
    engine: engine_status::Panel,
    monitor: Option<performance::Monitor>,
    prefs: Options,
    start: bool,
    page: usize,
    err: String,
}
impl Dialog {
    pub fn new(prefs: Options) -> Self {
        #[cfg(windows)]
        let start = tray::enabled();
        #[cfg(target_os = "linux")]
        let start = startup::enabled();
        #[cfg(not(any(windows, target_os = "linux")))]
        let start = false;
        Self {
            engine: Default::default(),
            monitor: None,
            prefs,
            start,
            page: 0,
            err: String::new(),
        }
    }
}
pub(super) fn heading(ui: &mut Ui, label: &str) {
    ui.add_space(6.);
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).strong().color(MINT).size(16.));
        let r = ui.available_rect_before_wrap();
        ui.painter().hline(
            r.x_range(),
            r.top() + 10.,
            Stroke::new(1_f32, Color32::from_gray(59)),
        );
    });
}
fn row(ui: &mut Ui, label: &str, f: impl FnOnce(&mut Ui)) {
    ui.push_id(label, |ui| {
        ui.horizontal(|ui| {
            ui.add_sized([235., 24.], Label::new(label).halign(Align::Min));
            f(ui);
        })
    });
}
fn choose(ui: &mut Ui, i: &mut usize, values: &[&str]) {
    *i = (*i).min(values.len() - 1);
    ComboBox::from_id_salt("choice")
        .width(ui.available_width() - 4.)
        .selected_text(values[*i])
        .show_ui(ui, |ui| {
            for (j, v) in values.iter().enumerate() {
                ui.selectable_value(i, j, *v);
            }
        });
}
fn check(ui: &mut Ui, label: &str, v: &mut bool) {
    row(ui, label, |ui| {
        ui.checkbox(v, "");
    });
}
fn info(ui: &mut Ui, label: &str, v: &str) {
    row(ui, label, |ui| {
        ui.colored_label(DIM, v);
    });
}
fn slider(ui: &mut Ui, label: &str, v: &mut u32, r: std::ops::RangeInclusive<u32>, suffix: &str) {
    row(ui, label, |ui| {
        ui.spacing_mut().slider_width = ui.available_width() - 92.;
        ui.add(Slider::new(v, r).suffix(suffix));
    });
}
const ACTIONS: [&str; 4] = [
    "Keep running",
    "Pause per monitor",
    "Pause all",
    "Stop (free memory)",
];
impl Options {
    fn preset(&mut self, i: usize) {
        self.fps = [15, 24, 30, 60][i];
        self.texture = [2, 1, 0, 0][i];
        self.post = i > 0;
        self.particles = i > 0;
        self.aa = i >= 2;
        self.smooth = i == 3;
        self.shadow = i;
        self.volume_light = i;
        self.occlusion = i.saturating_sub(1);
        self.soft = i >= 2;
    }
    fn performance(&mut self, ui: &mut Ui) {
        heading(ui, "Playback");
        ui.add_enabled_ui(cfg!(windows), |ui| {
 let conditions=["Other application focused","Other application maximized","Other application fullscreen","Display asleep","Laptop on battery"];
 for (i,name) in conditions.iter().enumerate(){
 if i==3{
 row(ui,"Other application playing audio",|ui|choose(ui,&mut self.other_audio,&["Keep running","Pause all","Stop (free memory)"]));
 }
 row(ui,name,|ui|choose(ui,&mut self.rules[i],&ACTIONS));
 }
 ui.collapsing("Application rules   ·   Edit",|ui|{
 ui.small("Override the foreground app rule by executable name. Sleep and battery rules still apply.");
 let mut remove=None;
 for (j,(name,i)) in self.apps.iter_mut().enumerate(){
 ui.push_id(j,|ui|ui.horizontal(|ui|{
 ui.add(TextEdit::singleline(name).desired_width(178.).hint_text("game.exe"));
 if ui.button("Remove").clicked(){remove=Some(j);}
 choose(ui,i,&ACTIONS);
 }));
 }
 if let Some(j)=remove{self.apps.remove(j);}
 if ui.button("+ Add application").clicked(){self.apps.push((String::new(),1));}
 });
 });
        ui.small("Window rules follow the foreground window on Windows. They apply to native wallpapers.");
        heading(ui, "Quality");
        ui.columns(4, |cols| {
            for (i, label) in ["Low", "Medium", "High", "Ultra"].iter().enumerate() {
                if cols[i]
                    .add_sized([cols[i].available_width(), 28.], Button::new(*label))
                    .clicked()
                {
                    self.preset(i);
                }
            }
        });
        slider(ui, "FPS", &mut self.fps, 1..=120, "");
        check(ui, "Post-processing", &mut self.post);
        check(ui, "Particle effects", &mut self.particles);
        check(ui, "Anti-aliasing · FXAA", &mut self.aa);
        ui.add_enabled_ui(cfg!(windows), |ui| {
            check(ui, "Smooth scaling · Windows", &mut self.smooth)
        });
        row(ui, "Texture resolution", |ui| {
            choose(
                ui,
                &mut self.texture,
                &["High quality", "Up to 2048 px", "Up to 1024 px"],
            )
        });
        ui.small("Texture limits and effects apply to OpenGL scenes. Smooth scaling uses the Windows desktop scaler.");
        heading(ui, "Lighting");
        let levels = ["Disabled", "Low", "Medium", "High"];
        row(ui, "Shadows", |ui| choose(ui, &mut self.shadow, &levels));
        ui.add_enabled_ui(self.shadow > 0, |ui| {
            check(ui, "Soft shadows (PCSS)", &mut self.soft);
            check(ui, "Override disabled casters", &mut self.force_cast);
        });
        row(ui, "Ambient occlusion (SSAO)", |ui| {
            choose(ui, &mut self.occlusion, &levels)
        });
        row(ui, "Volumetric lighting", |ui| {
            choose(ui, &mut self.volume_light, &levels)
        });
        slider(ui, "Lighting strength", &mut self.strength, 0..=100, "%");
        slider(ui, "Light from left", &mut self.light_x, 0..=100, "%");
        slider(ui, "Light from top", &mut self.light_y, 0..=100, "%");
        slider(ui, "Brightness relief", &mut self.relief, 0..=100, "%");
        ui.small("Screen-space lighting uses animated layers. Raise brightness relief for shadows and occlusion on flat scenes or local video. It estimates height from brightness.");
    }
}
impl Dialog {
    fn general(&mut self, ui: &mut Ui, monitors: &[display::Display]) {
        let p = &mut self.prefs;
        #[cfg(target_os = "linux")]
        {
            heading(ui, "Storage");
            ui.checkbox(
                &mut p.storage_optimizer,
                "Enable lossless local storage optimizer",
            );
            ui.small("Adds Optimize storage to local scenes on Btrfs. Compression preserves quality and logical file size. Snapshots and shared copies can increase disk usage.");
        }
        heading(ui, "Automatic startup");
        #[cfg(target_os = "linux")]
        {
            check(ui, "Start at sign-in", &mut self.start);
            ui.small("Restore saved wallpapers without opening the manager. Closing the window keeps playback running. Use Stop to clear a wallpaper.");
        }
        #[cfg(windows)]
        ui.add_enabled_ui(true, |ui| {
            check(ui, "Start with Windows", &mut self.start);
            check(ui, "Retry failed wallpaper startup", &mut p.recover);
            check(ui, "Safe start after hibernation", &mut p.pause_resume);
        });
        heading(ui, "Basic setup");
        info(ui, "Language", "English");
        check(ui, "Enable settings hotkey", &mut p.shortcut);
        row(ui, "Settings shortcut", |ui| {
            choose(
                ui,
                &mut p.hotkey,
                &["Ctrl + comma", "Ctrl + period", "Ctrl + F10"],
            )
        });
        check(ui, "Browser transitions", &mut p.animations);
        slider(ui, "Transition time", &mut p.duration, 0..=2000, " ms");
        heading(ui, "Displays");
        info(ui, "Monitor identification", "Managed");
        ui.collapsing("Manage monitors",|ui|{
 for (i,d) in monitors.iter().enumerate(){ui.label(d.label(i)).on_hover_text(&d.id);}
 ui.small("Use the display menu above the wallpaper preview to switch monitors or refresh them.");
 });
        #[cfg(windows)]
        {
            heading(ui, "Windows personalization");
            row(ui, "Adjust Windows background color", |ui| {
                choose(
                    ui,
                    &mut p.win_color,
                    &["Disabled", "Scheme color", "Average frame color"],
                )
            });
            slider(ui, "Desktop icon opacity", &mut p.icons, 0..=100, "%");
            check(ui, "Resume while switching windows", &mut p.switch_resume);
            check(ui, "Warn before replacing slideshow", &mut p.guard_slide);
            check(ui, "Disable Windows animation effects", &mut p.disable_fade);
            ui.small("Affects all Windows client-area transitions while Caerascape runs. Windows may also suppress the slideshow fade.");
            check(ui, "Override wallpaper image", &mut p.background);
            check(ui, "Override lock screen image", &mut p.lock_image);
            if p.background || p.lock_image || p.win_color != 0 {
                row(ui, "Use wallpaper from", |ui| {
                    let idx = monitors.iter().position(|d| d.id == p.windows_display);
                    ComboBox::from_id_salt("sync-display")
                        .selected_text(
                            idx.map_or_else(|| "Choose display".into(), |i| monitors[i].label(i)),
                        )
                        .show_ui(ui, |ui| {
                            for (i, d) in monitors.iter().enumerate() {
                                ui.selectable_value(
                                    &mut p.windows_display,
                                    d.id.clone(),
                                    d.label(i),
                                );
                            }
                        });
                });
                ui.small("OK and future wallpaper starts save a still from this display. Windows keeps the changes after you turn sync off. Lock screens are visible before sign-in.");
            }
            ui.horizontal_wrapped(|ui| {
                ui.hyperlink_to("Windows accent", "ms-settings:colors");
                ui.hyperlink_to(
                    "Background & slideshow",
                    "ms-settings:personalization-background",
                );
                ui.hyperlink_to("Lock screen", "ms-settings:lockscreen");
            });
        }
        #[cfg(windows)]
        check(ui, "Media integration · audio rules", &mut p.media);
        #[cfg(windows)]
        row(ui, "Media blocklist", |ui| {
            ui.add(
                TextEdit::singleline(&mut p.blocklist).hint_text("Ignore audio from a.exe, b.exe"),
            );
        });
        heading(ui, "Appearance");
        row(ui, "Theme", |ui| {
            choose(ui, &mut p.theme, &["Modern", "Midnight", "Graphite"])
        });
        row(ui, "Accent & background", |ui| {
            ui.color_edit_button_srgb(&mut p.accent);
            if ui.button("Reset").clicked() {
                p.accent = Options::default().accent;
            }
        });
        check(ui, "Use seasonal accent", &mut p.season);
        row(ui, "UI quality", |ui| {
            choose(
                ui,
                &mut p.ui_quality,
                &["Low · flat", "Medium · reduced", "High · full"],
            )
        });
        info(ui, "UI hardware acceleration", "OpenGL");
        heading(ui, "Audio");
        check(ui, "Audio output", &mut p.audio);
        #[cfg(windows)]
        check(ui, "Reload on output device change", &mut p.reload);
        slider(ui, "Output volume", &mut p.volume, 0..=100, "%");
        #[cfg(windows)]
        {
            check(ui, "Analyze default speaker output", &mut p.loopback);
            ui.small("Reactive scenes can use the Windows output mix, including other apps. Samples stay in memory. No microphone is used.");
        }
        #[cfg(not(windows))]
        info(ui, "Audio source", "Project soundtrack");
        slider(ui, "Spectrum sensitivity", &mut p.level, 0..=100, "%");
        slider(ui, "Spectrum threshold", &mut p.threshold, 0..=100, "%");
        heading(ui, "Video");
        #[cfg(windows)]
        {
            check(ui, "Use Windows video acceleration", &mut p.win_decoder);
            ui.small("Media Foundation can reduce CPU use but needs more memory. RAM caching selects OpenH264.");
        }
        info(ui, "Video fallback", "OpenH264 · local AVC");
        #[cfg(target_os = "linux")]
        check(ui, "Video hardware decoding · mpv", &mut p.hw);
        check(ui, "Load local video into RAM", &mut p.cache);
        info(ui, "Video loop", "Repeat");
        info(
            ui,
            "Imported videos",
            if cfg!(windows) {
                "Windows Media Foundation"
            } else {
                "mpv"
            },
        );
        heading(ui, "Advanced");
        ui.add_enabled_ui(cfg!(windows), |ui| {
            row(ui, "Process priority", |ui| {
                choose(
                    ui,
                    &mut p.priority,
                    &["Below normal", "Normal", "Above normal"],
                )
            });
            check(ui, "Use high-precision timers", &mut p.timer);
            check(ui, "Request restart after crash", &mut p.restart);
        });
        #[cfg(windows)]
        {
            check(ui, "Pause fully covered displays", &mut p.pause_covered);
            check(ui, "Pause when VRAM runs low", &mut p.vram_guard);
            ui.small("VRAM monitoring requires an OpenGL driver with NVX memory reporting. Playback resumes above 128 MiB free.");
        }
        info(ui, "Shader compiler", "OpenGL driver · GLSL");
        heading(ui, "Developers");
        row(ui, "Log level", |ui| {
            choose(
                ui,
                &mut p.log,
                &["Off", "Playback errors", "Playback events"],
            )
        });
        ui.small(data_dir().join("playback.log").display().to_string());
        ui.small("Caerascape has no Chromium runtime, CEF flags or browser developer tools.");
        heading(ui, "Reset");
        if ui.button("Reset preferences to defaults").clicked() {
            *p = Options::default();
        }
        ui.small(
            "Keeps startup registration, wallpapers, presets and playlists. Select OK to save.",
        );
    }
}
impl App {
    pub fn appearance(&self, ctx: &Context) {
        let p = &self.lib.options;
        use chrono::Datelike;
        let [r, g, b] = if p.season {
            match chrono::Local::now().month() {
                3..=5 => [99, 207, 161],
                6..=8 => [255, 185, 94],
                9..=11 => [233, 147, 126],
                _ => [148, 194, 255],
            }
        } else {
            p.accent
        };
        #[cfg(windows)]
        unsafe {
            use windows_sys::{Win32::System::Recovery::*, core::w};
            if p.restart {
                RegisterApplicationRestart(w!("--tray"), RESTART_NO_PATCH | RESTART_NO_REBOOT);
            } else {
                UnregisterApplicationRestart();
            }
        }
        ctx.style_mut(|s| {
            let default = Visuals::dark();
            s.visuals.window_shadow = if p.ui_quality == 2 {
                default.window_shadow
            } else {
                epaint::Shadow::NONE
            };
            s.visuals.popup_shadow = if p.ui_quality > 0 {
                default.popup_shadow
            } else {
                epaint::Shadow::NONE
            };
            s.visuals.window_corner_radius = CornerRadius::same([0, 6, 12][p.ui_quality.min(2)]);
            s.animation_time = if p.animations && p.ui_quality != 0 {
                p.duration as f32 / 1000.
            } else {
                0.
            };
            s.visuals.selection.bg_fill = Color32::from_rgb(r, g, b).gamma_multiply(0.55);
            s.visuals.hyperlink_color = Color32::from_rgb(r, g, b);
        });
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::System::Threading::*;
            SetPriorityClass(
                GetCurrentProcess(),
                [
                    BELOW_NORMAL_PRIORITY_CLASS,
                    NORMAL_PRIORITY_CLASS,
                    ABOVE_NORMAL_PRIORITY_CLASS,
                ][p.priority.min(2)],
            );
        }
    }
    pub fn preferences(&mut self, ctx: &Context) {
        let Some(mut d) = self.dialog.take() else {
            return;
        };
        let mut done = false;
        let mut save = false;
        let popup=Modal::new(Id::new("preferences")).show(ctx,|ui|{
 ui.set_width(555.);
 ui.spacing_mut().item_spacing=vec2(8.,7.);
 ui.spacing_mut().button_padding=vec2(10.,5.);
 ui.heading("Caerascape settings");
 ui.horizontal(|ui|{
 for (i,label) in ["Performance","General","Plugins","Engine status","About"].iter().enumerate(){
 ui.selectable_value(&mut d.page,i,*label);
 }
 });
 ui.separator();
 if d.page != 3 { d.monitor = None; }
 let h=(ctx.content_rect().height()-215.).clamp(175.,580.);
 ScrollArea::vertical().id_salt(d.page).max_height(h).auto_shrink([false,false]).show(ui,|ui|{
 match d.page{
 0=>d.prefs.performance(ui),
 1=>d.general(ui,&self.displays),
 2=>{
 heading(ui,"Built-in modules");
 check(ui,"Pointer interaction",&mut d.prefs.pointer);
 check(ui,"Scene particles",&mut d.prefs.particles);
 check(ui,"Scene effects",&mut d.prefs.post);
 ui.label("Third-party Wallpaper Engine plugins cannot be loaded.");
 },
 3=>{
 d.monitor.get_or_insert_with(|| performance::Monitor::start(&self.playing)).show(ui,&self.playing);
 ui.separator();
 d.engine.show(ui,&self.lib);
 },
 _=>{
 heading(ui,"Caerascape");
 let version=env!("CARGO_PKG_VERSION");
 let os=std::env::consts::OS;
 let arch=std::env::consts::ARCH;
 ui.label(format!("Version {version}  ·  {os}  ·  {arch}"));
 ui.label("Rust  /  OpenGL  /  OpenH264  /  Spine 4.2");
 ui.label("An independent wallpaper player. Choose a local wallpaper folder in Library.");
 }
 }
 });
 ui.separator();
 if !d.err.is_empty(){ui.colored_label(Color32::LIGHT_RED,&d.err);}
 ui.with_layout(Layout::right_to_left(Align::Center),|ui|{
 done=ui.button("Cancel").clicked();
 save=ui.add(Button::new("     OK     ").fill(Color32::from_rgb(43,91,140))).clicked();
 });
 });
        if done || popup.should_close() {
            return;
        }
        if !save {
            self.dialog = Some(d);
            return;
        }
        #[cfg(windows)]
        if (d.prefs.background || d.prefs.lock_image || d.prefs.win_color != 0)
            && !self
                .displays
                .iter()
                .any(|m| m.id == d.prefs.windows_display)
        {
            d.err = "Choose a Windows personalization display in General.".into();
            self.dialog = Some(d);
            return;
        }
        #[cfg(windows)]
        if d.start != tray::enabled()
            && let Err(e) = tray::set_enabled(d.start)
        {
            d.err = e.to_string();
            self.dialog = Some(d);
            return;
        }
        #[cfg(target_os = "linux")]
        if d.start != startup::enabled()
            && let Err(e) = startup::set_enabled(d.start)
        {
            d.err = e.to_string();
            self.dialog = Some(d);
            return;
        }
        if self.lib.options == d.prefs {
            return;
        }
        // Storage controls only affect the manager. Leave running players alone.
        self.lib.options.storage_optimizer = d.prefs.storage_optimizer;
        if self.lib.options == d.prefs {
            self.persist();
            return;
        }
        self.lib.options = d.prefs;
        self.persist();
        self.appearance(ctx);
        #[cfg(windows)]
        if ipc::client(){return;}
        self.reload_players();
    }
    pub(crate) fn reload_players(&mut self){
        let mut errors = vec![];
        #[cfg(windows)]
        if let Err(e) = self
            .shell
            .set(self.lib.options.icons, self.lib.options.disable_fade)
        {
            errors.push(e);
        }
        for i in 0..self.displays.len() {
            let d = self.displays[i].clone();
            if let Some(a) = self.playing.get_mut(&d.id)
                && let Some(saved) = self.lib.displays[&d.id].applied.as_ref()
            {
                let mut playback = saved.settings.clone();
                playback.options = self.lib.options.clone();
                match Player::start(a.path.clone(), playback, a.clip.clone(), d) {
                    Ok(player) => {
                        a.desktop = player;
                        a.texture = None;
                    }
                    Err(e) => errors.push(format!("Display {} · {e}", i + 1)),
                }
            }
        }
        self.message = errors.join("  ");
    }
}

#[test]
fn quality_and_settings_round_trip() {
    let mut lib: Library = serde_json::from_str("{}").unwrap();
    assert_eq!(lib.options.fps, 15);
    assert!(!lib.options.storage_optimizer);
    lib.options.storage_optimizer = true;
    assert_eq!(lib.options.rules, [0, 1, 1, 3, 0]);
    lib.options.preset(3);
    lib.options.apps.push(("game.exe".into(), 1));
    let round: Library = serde_json::from_slice(&serde_json::to_vec(&lib).unwrap()).unwrap();
    assert!(round.options == lib.options);
    assert_eq!(round.options.fps, 60);
    assert!(round.options.smooth);
}
#[test]
fn panel_layout() {
    let ctx = Context::default();
    let mut d = Dialog::new(Options::default());
    for page in 0..2 {
        for _ in 0..3 {
            let _ = ctx.run(RawInput::default(), |ctx| {
                Modal::new(Id::new("test")).show(ctx, |ui| {
                    ui.set_width(555.);
                    ui.spacing_mut().item_spacing = vec2(8., 7.);
                    ui.spacing_mut().button_padding = vec2(10., 5.);
                    if page == 0 {
                        d.prefs.performance(ui)
                    } else {
                        d.general(ui, &[])
                    };
                    assert!(
                        ui.min_rect().width() < 570.,
                        "unexpected width {}",
                        ui.min_rect().width()
                    );
                });
            });
        }
    }
}
