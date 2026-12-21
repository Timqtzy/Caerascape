use super::*;
pub fn changed(s: &Settings) -> bool {
    s.filter != 0 || s.brightness != 0 || s.saturation != 0 || s.contrast != 0
}
pub fn filter(img: &mut image::RgbaImage, s: &Settings) {
    if !changed(s) {
        return;
    }
    let c = 1. + s.contrast as f32 / 100.;
    let bias = 128. * (1. - c) + s.brightness as f32 * 2.55;
    let sat = 1. + s.saturation as f32 / 100.;
    for px in img.as_mut().chunks_exact_mut(4) {
        let (b, g, r) = (px[0] as f32, px[1] as f32, px[2] as f32);
        let l = 0.299 * r + 0.587 * g + 0.114 * b;
        let rgb = match s.filter {
            1 => [l, l, l],
            2 => [l * 0.85, l * 1.07, l * 1.22],
            3 => [255. - b, 255. - g, 255. - r],
            4 => [b * 0.85, g, r * 1.1],
            5 => [b * 1.1, g, r * 0.85],
            _ => [b, g, r],
        };
        for k in 0..3 {
            px[k] = ((l + (rgb[k] - l) * sat) * c + bias) as u8;
        }
    }
}
#[derive(Serialize, Deserialize)]
struct Playlist {
    minutes: u32,
    queue: Vec<PathBuf>,
}
fn save<T: Serialize>(name: &str, data: &T) -> Result<(), String> {
    if let Some(path) = rfd::FileDialog::new().set_file_name(name).save_file() {
        fs::write(
            path,
            serde_json::to_vec_pretty(data).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}
fn load<T: serde::de::DeserializeOwned>() -> Result<Option<T>, String> {
    let Some(path) = rfd::FileDialog::new()
        .add_filter("Caerascape JSON", &["json"])
        .pick_file()
    else {
        return Ok(None);
    };
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|e| format!("Invalid file · {e}"))
}
impl App {
    pub fn wallpaper_controls(&mut self, ui: &mut Ui, path: &PathBuf) {
        let key = self.key();
        let s = &mut self.lib.displays.get_mut(&key).unwrap().settings;
        let old = s.clone();
        if bridge::is_project(path) || ext(path) == "pkg" {
            let meta = self.property_cache.entry(path.clone()).or_insert_with(|| {
                if ext(path) == "pkg"
                    && !crate::scene::Package::open(path).is_ok_and(|pkg| pkg.has_coast())
                {
                    return serde_json::Value::Null;
                }
                fs::read(path.with_file_name("project.json"))
                    .ok()
                    .and_then(|b| serde_json::from_slice(&b).ok())
                    .unwrap_or_default()
            });
            let id = path
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                .unwrap_or("");
            if let Some(props) = meta["general"]["properties"].as_object()
                && props.len() > 1
            {
                ui.collapsing("Project controls", |ui| {
                    let mut overrides = s.project.get(id).cloned().unwrap_or_default();
                    for (key, prop) in props {
                        if key == "schemecolor" {
                            continue;
                        }
                        let label = match (id, key.as_str()) {
                            ("3855050396", "bgm" | "visualizer" | "vizgain") => continue,
                            ("3855050396", "master") => "Animations",
                            ("3855050396", "hair") => "Hair and ribbon",
                            ("3855050396", "tuft") => "Flyaway hair",
                            ("3855050396", "jacket") => "Jacket",
                            ("3855050396", "hem") => "Hem",
                            ("3855050396", "sea") => "Waves",
                            ("3855050396", "foam") => "Breakers",
                            ("3855050396", "lights") => "Shore lights",
                            ("3855050396", "rate") => "Animation speed",
                            ("3855050396", "clock") => "Clock",
                            ("3855050396", "clocklight") => "Clock brightness",
                            ("3854448174", "music") => "Music",
                            ("3854448174", "musicvolume") => "Music volume",
                            ("3854448174", "clickresponse") => "React to clicks",
                            ("3854448174", "background") => "Background",
                            ("3854448174", "dancefrequency") => "Dance frequency",
                            ("3854448174", "extramoves") => "Extra moves",
                            ("3854448174", "beatflip") => "Beat flip",
                            ("3854448174", "flipinterval") => "Flip interval",
                            ("3854448174", "snapsound") => "Snap sound",
                            ("3854448174", "snapvolume") => "Snap volume",
                            ("3854448174", _) => continue,
                            ("3855712186", "backgroundcolor") => "Stage color",
                            ("3855712186", "ripples") => "Click ripples",
                            ("3855712186", "shelfscale") => "Sticker size",
                            ("3855712186", _) => continue,
                            ("3857329793", "background") => "Background",
                            ("3531814034", "idleanimation") => "Idle variations",
                            ("3531814034", "introanimation") => "Intro animation",
                            ("3531814034", "headpatting") => "Head pats",
                            ("3531814034", "mousetracking") => "Look at pointer",
                            ("3531814034", "voicelines") => "Voice lines",
                            ("3531814034", "voicevolume") => "Voice volume",
                            ("3531814034", "bgmvolume") => "Music volume",
                            ("3531814034", "positionx") => "Horizontal offset",
                            ("3531814034", "positiony") => "Vertical offset",
                            ("3531814034", "scale") => "Scale",
                            ("3531814034", _) => continue,
                            _ => prop["text"]
                                .as_str()
                                .unwrap_or(key)
                                .split('/')
                                .next_back()
                                .unwrap_or(key),
                        };
                        let val = overrides.get(key).unwrap_or(&prop["value"]);
                        let update = ui
                            .push_id(key, |ui| -> Option<serde_json::Value> {
                                match prop["type"].as_str()? {
                                    "combo" if matches!(id, "3854448174" | "3857329793") => {
                                        let choices = prop["options"].as_array()?;
                                        let title = choices
                                            .iter()
                                            .find(|e| &e["value"] == val)
                                            .and_then(|e| e["label"].as_str())
                                            .unwrap_or("Select");
                                        let mut result = None;
                                        ComboBox::from_label(label).selected_text(title).show_ui(
                                            ui,
                                            |ui| {
                                                for entry in choices {
                                                    if id == "3854448174"
                                                        && key == "background"
                                                        && !matches!(
                                                            entry["value"].as_str(),
                                                            Some("comic" | "bar")
                                                        )
                                                    {
                                                        continue;
                                                    }
                                                    if ui
                                                        .selectable_label(
                                                            &entry["value"] == val,
                                                            entry["label"].as_str().unwrap_or(""),
                                                        )
                                                        .clicked()
                                                    {
                                                        result = Some(entry["value"].clone());
                                                    }
                                                }
                                            },
                                        );
                                        result
                                    }
                                    "bool" => {
                                        let mut v = val.as_bool()?;
                                        ui.checkbox(&mut v, label).changed().then(|| v.into())
                                    }
                                    "slider" => {
                                        let mut v = val.as_f64()?;
                                        let lo = prop["min"].as_f64()?;
                                        let hi = prop["max"].as_f64()?;
                                        if lo >= hi {
                                            return None;
                                        }
                                        ui.label(label);
                                        ui.add(Slider::new(&mut v, lo..=hi).step_by(
                                            prop["step"].as_f64().unwrap_or(1.).max(0.0001),
                                        ))
                                        .changed()
                                        .then(|| v.into())
                                    }
                                    "color" => {
                                        let mut v = [0.; 3];
                                        for (c, x) in
                                            v.iter_mut().zip(val.as_str()?.split_whitespace())
                                        {
                                            *c = x.parse::<f32>().ok()?.clamp(0., 1.);
                                        }
                                        ui.horizontal(|ui| {
                                            ui.label(label);
                                            ui.color_edit_button_rgb(&mut v).changed().then(|| {
                                                format!("{} {} {}", v[0], v[1], v[2]).into()
                                            })
                                        })
                                        .inner
                                    }
                                    _ => None,
                                }
                            })
                            .inner;
                        if let Some(v) = update {
                            overrides[key] = v;
                        }
                    }
                    if ui.button("Restore project defaults").clicked() {
                        s.project.remove(id);
                    } else if !overrides.is_null() {
                        s.project.insert(id.into(), overrides);
                    }
                });
            }
        }
        ui.separator();
        ui.spacing_mut().item_spacing = vec2(7., 7.);
        ui.spacing_mut().button_padding = vec2(10., 5.);
        ui.horizontal(|ui| {
            ui.strong("Wallpaper settings");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("Reset").clicked() {
                    let project = std::mem::take(&mut s.project);
                    *s = Settings::default();
                    s.project = project;
                }
            });
        });
        ui.horizontal(|ui| {
            ui.label("Scheme color");
            ui.color_edit_button_srgb(&mut s.scheme)
                .on_hover_text("Background around fitted images");
        });
        ui.spacing_mut().slider_width = 99.;
        ui.add(
            Slider::new(&mut s.speed, 0.25..=2.)
                .step_by(0.05)
                .fixed_decimals(2)
                .suffix("×")
                .text("Playback rate"),
        );
        ui.horizontal(|ui| {
            ui.label("Alignment");
            ComboBox::from_id_salt("align")
                .selected_text(if s.cover { "Cover" } else { "Fit" })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut s.cover, true, "Cover");
                    ui.selectable_value(&mut s.cover, false, "Fit");
                });
            ui.checkbox(&mut s.flip, "Flip");
        });
        if bridge::is_project(path) {
            ui.checkbox(&mut s.mute, "Mute project audio");
        }
        ui.add_enabled_ui(
            bridge::is_project(path) || ext(path) == "pkg" || cfg!(windows),
            |ui| {
                ui.horizontal(|ui| {
                    ui.label("Image filter");
                    let names = ["None", "Grayscale", "Sepia", "Invert", "Warm", "Cool"];
                    ComboBox::from_id_salt("filter")
                        .selected_text(names[s.filter.min(5)])
                        .width(148.)
                        .show_ui(ui, |ui| {
                            for (i, n) in names.iter().enumerate() {
                                ui.selectable_value(&mut s.filter, i, *n);
                            }
                        });
                });
                ui.collapsing("Show color options", |ui| {
                    ui.add(Slider::new(&mut s.brightness, -100..=100).text("Brightness"));
                    ui.add(Slider::new(&mut s.contrast, -100..=100).text("Contrast"));
                    ui.add(Slider::new(&mut s.saturation, -100..=100).text("Saturation"));
                });
            },
        );
        ui.horizontal(|ui| {
            ui.label("Presets");
            if ui.button("Load").clicked() {
                match load::<serde_json::Value>() {
                    Ok(Some(v)) => {
                        if v.get("speed").is_some()
                            && let Ok(mut value) = serde_json::from_value::<Settings>(v)
                        {
                            value.speed = value.speed.clamp(0.25, 2.);
                            value.filter = value.filter.min(5);
                            *s = value;
                        } else {
                            self.message = "Choose a Caerascape wallpaper preset.".into()
                        }
                    }
                    Err(e) => self.message = e,
                    _ => {}
                }
            }
            if ui.button("Save").clicked()
                && let Err(e) = save("preset.json", s)
            {
                self.message = e;
            }
        });
        if old != *s {
            self.persist();
        }
    }
    pub fn playlist_tools(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            if ui.button("Load playlist").clicked() {
                match load::<Playlist>() {
                    Ok(Some(list)) => {
                        let mut queue = Vec::new();
                        for path in list.queue {
                            if !path.is_file()
                                || !(bridge::is_project(&path)
                                    || TYPES.contains(&ext(&path).as_str()))
                                || queue.contains(&path)
                            {
                                continue;
                            }
                            if !self.paths.contains(&path) {
                                self.covers.push(thumb(ui.ctx(), &path));
                                self.paths.push(path.clone());
                                self.lib.imports.push(path.clone());
                            }
                            queue.push(path);
                        }
                        if queue.is_empty() {
                            self.message = "No playable files found in this playlist.".into();
                        } else {
                            let key = self.key();
                            let prof = self.lib.displays.get_mut(&key).unwrap();
                            prof.queue = queue;
                            prof.minutes = list.minutes.clamp(1, 1440);
                            self.persist();
                        }
                    }
                    Err(e) => self.message = e,
                    _ => {}
                }
            }
            if ui.button("Save playlist").clicked()
                && let Err(e) = save(
                    "playlist.json",
                    &Playlist {
                        queue: self.profile().queue.clone(),
                        minutes: self.profile().minutes,
                    },
                )
            {
                self.message = e;
            }
            if ui.button("+ Add wallpaper").clicked()
                && let Some(files) = rfd::FileDialog::new()
                    .add_filter("Wallpapers", TYPES)
                    .pick_files()
            {
                self.import(ui.ctx(), files.clone());
                self.tab = Tab::Playlist;
                let key = self.key();
                let q = &mut self.lib.displays.get_mut(&key).unwrap().queue;
                for p in files {
                    if self.paths.contains(&p) && !q.contains(&p) {
                        q.push(p);
                    }
                }
                self.persist();
            }
        });
    }
}
#[test]
fn filters_preserve_bgra_alpha() {
    let mut im = image::RgbaImage::from_pixel(1, 1, image::Rgba([0, 0, 255, 199]));
    filter(
        &mut im,
        &Settings {
            filter: 1,
            ..Default::default()
        },
    );
    assert_eq!(im.as_raw(), &[76, 76, 76, 199]);
}
