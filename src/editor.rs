use super::*;
use image::{Rgba, RgbaImage};
#[derive(Serialize, Deserialize, Clone, PartialEq)]
pub struct Design {
    pub title: String,
    photo: Option<PathBuf>,
    top: [u8; 3],
    bottom: [u8; 3],
    light: [u8; 3],
    x: f32,
    y: f32,
    glow: f32,
    blend: f32,
    zoom: f32,
    pan: [f32; 2],
    brightness: f32,
    stars: u32,
    portrait: bool,
    animated: bool,
}
impl Default for Design {
    fn default() -> Self {
        Self {
            title: "Afterglow".into(),
            photo: None,
            top: [19, 25, 68],
            bottom: [236, 109, 130],
            light: [255, 211, 135],
            x: 0.63,
            y: 0.63,
            glow: 0.94,
            blend: 0.,
            zoom: 1.,
            pan: [0.5, 0.5],
            brightness: 0.,
            stars: 100,
            portrait: false,
            animated: true,
        }
    }
}
#[derive(Default)]
pub struct Editor {
    pub d: Design,
    photo: Option<RgbaImage>,
    cache: Option<(Design, TextureHandle)>,
    export: Option<std::thread::JoinHandle<Result<PathBuf, String>>>,
}
impl Design {
    fn size(&self, small: bool) -> (u32, u32) {
        let (w, h) = if small || self.animated {
            (800, 450)
        } else {
            (1920, 1080)
        };
        if self.portrait { (h, w) } else { (w, h) }
    }
    fn render(&self, source: Option<&RgbaImage>, small: bool) -> RgbaImage {
        let (w, h) = self.size(small);
        let photo = source.map(|img| {
            let scale =
                (w as f32 / img.width() as f32).max(h as f32 / img.height() as f32) * self.zoom;
            let cw = ((w as f32 / scale).round() as u32).clamp(1, img.width());
            let ch = ((h as f32 / scale).round() as u32).clamp(1, img.height());
            let x = ((img.width() - cw) as f32 * self.pan[0]) as u32;
            let y = ((img.height() - ch) as f32 * self.pan[1]) as u32;
            image::imageops::resize(
                &image::imageops::crop_imm(img, x, y, cw, ch).to_image(),
                w,
                h,
                if small {
                    image::imageops::FilterType::Nearest
                } else {
                    image::imageops::FilterType::Triangle
                },
            )
        });
        RgbaImage::from_fn(w, h, |x, y| {
            let u = x as f32 / w as f32;
            let v = y as f32 / h as f32;
            let dx = (u - self.x) * w as f32 / h as f32;
            let light = self.glow * (-5. * (dx * dx + (v - self.y).powi(2))).exp();
            let mut p = [255; 4];
            for (j, c) in p.iter_mut().take(3).enumerate() {
                let color = (self.top[j] as f32 * (1. - v) + self.bottom[j] as f32 * v)
                    * (1. - light)
                    + self.light[j] as f32 * light;
                let val = if let Some(img) = &photo {
                    let pix = img.get_pixel(x, y);
                    let weight = (1. - self.blend) * pix[3] as f32 / 255.;
                    color * (1. - weight) + pix[j] as f32 * weight
                } else {
                    color
                };
                *c = (val + self.brightness) as u8;
            }
            Rgba(p)
        })
    }
    fn dots(&self, t: f32, mut draw: impl FnMut(f32, f32, f32)) {
        for i in 0..self.stars {
            let rand = |n: u32| {
                let n = (n ^ (n >> 16)).wrapping_mul(0x7feb352d);
                let n = (n ^ (n >> 15)).wrapping_mul(0x846ca68b);
                (n ^ (n >> 16)) as f32 / u32::MAX as f32
            };
            let x = rand(i + 5) + 0.012 * (t * std::f32::consts::TAU + i as f32).sin();
            let y = rand(i + 1001) - t;
            draw(
                x.rem_euclid(1.),
                y.rem_euclid(1.),
                if i % 5 == 0 { 2. } else { 1. },
            );
        }
    }
    fn save(&self, photo: Option<&RgbaImage>, folder: &std::path::Path) -> Result<PathBuf, String> {
        let title = self
            .title
            .trim()
            .chars()
            .filter(|c| c.is_alphanumeric() || " -_".contains(*c))
            .take(56)
            .collect::<String>();
        if title.trim().is_empty() {
            return Err("Enter a title with letters or numbers.".into());
        }
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = folder.join(stamp.to_string());
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join(format!(
            "{}.{}",
            title.trim(),
            if self.animated { "gif" } else { "png" }
        ));
        let mut img = self.render(photo, false);
        let (w, h) = img.dimensions();
        if self.animated {
            let quant = color_quant::NeuQuant::new(10, 255, &img);
            let mut colors = quant.color_map_rgb();
            colors.extend([255, 255, 255]);
            let base: Vec<_> = img.pixels().map(|p| quant.index_of(&p.0) as u8).collect();
            let file = fs::File::create(&path).map_err(|e| e.to_string())?;
            let mut enc = gif::Encoder::new(std::io::BufWriter::new(file), w as _, h as _, &colors)
                .map_err(|e| e.to_string())?;
            enc.set_repeat(gif::Repeat::Infinite)
                .map_err(|e| e.to_string())?;
            for i in 0..48 {
                let mut frame = base.clone();
                self.dots(i as f32 / 48., |x, y, r| {
                    let x = (x * w as f32) as u32;
                    let y = (y * h as f32) as u32;
                    for yy in y..(y + r as u32).min(h) {
                        for xx in x..(x + r as u32).min(w) {
                            frame[(yy * w + xx) as usize] = 255;
                        }
                    }
                });
                enc.write_frame(&gif::Frame {
                    width: w as _,
                    height: h as _,
                    buffer: frame.into(),
                    delay: 10,
                    ..Default::default()
                })
                .map_err(|e| e.to_string())?;
            }
            use std::io::Write;
            enc.into_inner()
                .map_err(|e| e.to_string())?
                .flush()
                .map_err(|e| e.to_string())?;
        } else {
            self.dots(0., |x, y, r| {
                let x = (x * w as f32) as u32;
                let y = (y * h as f32) as u32;
                for yy in y..(y + 2 * r as u32).min(h) {
                    for xx in x..(x + 2 * r as u32).min(w) {
                        img.put_pixel(xx, yy, Rgba([255; 4]));
                    }
                }
            });
            img.save(&path).map_err(|e| e.to_string())?;
        }
        fs::write(
            dir.join("design.json"),
            serde_json::to_vec_pretty(self).unwrap(),
        )
        .map_err(|e| e.to_string())?;
        Ok(path)
    }
}
impl Editor {
    pub fn busy(&self) -> bool {
        self.export.is_some()
    }
    pub fn load(&mut self, p: PathBuf) -> Result<(), String> {
        let mut d = Design::default();
        if p.starts_with(data_dir().join("designs"))
            && let Ok(bytes) = fs::read(p.with_file_name("design.json"))
        {
            d = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        } else {
            d.title = name(&p);
            d.photo = Some(p);
            d.stars = 0;
            d.animated = false;
        }
        self.photo = d
            .photo
            .as_ref()
            .map(|p| image::open(p).map(|im| im.into_rgba8()))
            .transpose()
            .map_err(|e| e.to_string())?;
        self.cache = None;
        self.d = d;
        Ok(())
    }
    pub fn canvas(&mut self, ui: &mut Ui) {
        let d = &mut self.d;
        if self.cache.as_ref().is_none_or(|c| c.0 != *d) {
            let img = d.render(self.photo.as_ref(), true);
            let pixels =
                ColorImage::from_rgba_unmultiplied([img.width() as _, img.height() as _], &img);
            self.cache = Some((
                d.clone(),
                ui.ctx().load_texture("art", pixels, TextureOptions::LINEAR),
            ));
        }
        let tex = &self.cache.as_ref().unwrap().1;
        let area = ui.available_rect_before_wrap();
        let size = tex.size_vec2()
            * (area.width() / tex.size_vec2().x).min(area.height() / tex.size_vec2().y);
        let rect = Rect::from_center_size(area.center(), size);
        Image::new(tex).corner_radius(10).paint_at(ui, rect);
        let response = ui.interact(rect, ui.id().with("light"), Sense::click_and_drag());
        if let Some(pos) = response.interact_pointer_pos() {
            let f = (pos - rect.min) / size;
            d.x = f.x.clamp(0., 1.);
            d.y = f.y.clamp(0., 1.);
        }
        let t = if d.animated {
            ui.ctx().request_repaint_after(Duration::from_millis(40));
            ui.input(|i| (i.time % 4.8 / 4.8) as f32)
        } else {
            0.
        };
        d.dots(t, |x, y, r| {
            ui.painter().circle_filled(
                rect.min + vec2(x, y) * size,
                r * size.x / tex.size_vec2().x * 0.65,
                Color32::WHITE,
            );
        });
    }
    pub fn finish(&mut self) -> Option<Result<PathBuf, String>> {
        if self.export.as_ref()?.is_finished() {
            Some(
                self.export
                    .take()?
                    .join()
                    .unwrap_or_else(|_| Err("Export failed".into())),
            )
        } else {
            None
        }
    }
    pub fn controls(&mut self, ui: &mut Ui, msg: &mut String) {
        if self.export.is_some() {
            ui.spinner();
            ui.label("Rendering wallpaper…");
            return;
        }
        ui.horizontal(|ui| {
            if ui.button("New").clicked() {
                *self = Self::default();
            }
            if ui.button("Choose image").clicked()
                && let Some(p) = rfd::FileDialog::new()
                    .add_filter("Image", &["jpg", "jpeg", "png", "webp", "bmp", "gif"])
                    .pick_file()
                && let Err(e) = self.load(p)
            {
                *msg = e;
            }
        });
        let d = &mut self.d;
        ui.add(TextEdit::singleline(&mut d.title).hint_text("Title"));
        ui.horizontal(|ui| {
            ui.selectable_value(&mut d.portrait, false, "Landscape");
            ui.selectable_value(&mut d.portrait, true, "Portrait");
        });
        ui.separator();
        ui.label("Sky, horizon and light");
        ui.horizontal(|ui| {
            for c in [&mut d.top, &mut d.bottom, &mut d.light] {
                ui.color_edit_button_srgb(c);
            }
        });
        ui.colored_label(DIM, "Drag on the canvas to move the light.");
        ui.spacing_mut().slider_width = 108.;
        ui.add(Slider::new(&mut d.glow, 0.0..=1.0).text("Glow"));
        if self.photo.is_some() {
            ui.add(Slider::new(&mut d.blend, 0.0..=1.0).text("Tint"));
            ui.add(Slider::new(&mut d.zoom, 1.0..=4.0).text("Zoom"));
            ui.add(Slider::new(&mut d.pan[0], 0.0..=1.0).text("Pan X"));
            ui.add(Slider::new(&mut d.pan[1], 0.0..=1.0).text("Pan Y"));
        }
        ui.add(Slider::new(&mut d.brightness, -100.0..=100.0).text("Exposure"));
        ui.add(Slider::new(&mut d.stars, 0..=500).text("Stars"));
        ui.horizontal(|ui| {
            ui.selectable_value(&mut d.animated, false, "Still PNG");
            ui.selectable_value(&mut d.animated, true, "Loop GIF");
        });
        if d.animated && d.stars == 0 {
            d.stars = 80;
        }
        let (w, h) = d.size(false);
        ui.colored_label(DIM, format!("{w} × {h}"));
        if primary(ui, "Save to library") {
            let d = d.clone();
            let img = self.photo.clone();
            self.export = Some(std::thread::spawn(move || {
                d.save(img.as_ref(), &data_dir().join("designs"))
            }));
        }
    }
}
#[test]
fn edit_roundtrip() {
    let dir = std::env::temp_dir().join("caerascape-export-tests");
    for animated in [false, true] {
        let d = Design {
            animated,
            portrait: true,
            ..Default::default()
        };
        let file = d.save(None, &dir).unwrap();
        assert_eq!(image::image_dimensions(&file).unwrap(), d.size(false));
        let clip = Clip::read(&file).unwrap();
        assert_eq!(clip.animated(), animated);
        assert!(file.with_file_name("design.json").exists());
        fs::remove_file(file.with_file_name("design.json")).unwrap();
        fs::remove_file(&file).unwrap();
        fs::remove_dir(file.parent().unwrap()).unwrap();
    }
}
