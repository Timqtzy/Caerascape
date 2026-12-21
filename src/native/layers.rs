use super::*;
use ab_glyph::{Font, FontArc, ScaleFont};
use chrono::Local;
use glam::{Affine2, Vec2};
#[derive(Clone, Copy)]
pub struct Transform {
    pub mat: Affine2,
    pub alpha: f32,
}
pub fn quad(x: f32, y: f32, w: f32, h: f32, r: f32) -> [Vertex; 4] {
    let (s, c) = r.sin_cos();
    QUAD.map(|[a, b, u, v]| {
        let a = a * w / 2.;
        let b = -b * h / 2.;
        [
            (x + a * c - b * s) / 1920. - 1.,
            (y + a * s + b * c) / 1080. - 1.,
            u,
            v,
        ]
    })
}
fn id(o: &V) -> i64 {
    o["id"].as_i64().unwrap_or(-1)
}
// Resolve visibility after binding project properties. A disabled group must
// suppress its descendants before we allocate particle systems or load shaders.
fn visible<'a>(objects: &'a [V], mut object: &'a V) -> bool {
    for _ in 0..=objects.len() {
        if val(&object["visible"]) == false {
            return false;
        }
        let Some(parent) = object["parent"].as_i64() else {
            return true;
        };
        let Some(next) = objects.iter().find(|p| id(p) == parent) else {
            return true;
        };
        object = next;
    }
    false
}
#[derive(Default)]
struct Scripts {
    drag: Option<Vec2>,
    offset: Vec2,
    down: bool,
    hide: bool,
    fade: f32,
    hover: f32,
    audio: [f32; 16],
}
impl Scripts {
    fn update(&mut self, objs: &[V], s: &State) {
        let mouse = Vec2::new(s.mouse[0] * 3840., s.mouse[1] * 2160.);
        // Each frequency ring selects a different bin for its angular response.
        for (i, level) in self.audio.iter_mut().enumerate() {
            *level += (s.band(i, 16) - *level) * (1.7 * s.dt).min(1.);
        }
        let mut hover = false;
        for o in objs {
            let [x, y, _] = vec3(&o["origin"], 0.);
            let delta = mouse - Vec2::new(x, y);
            if o["alpha"]["script"]
                .as_str()
                .is_some_and(|v| v.contains("cursorClick"))
            {
                let [w, h, _] = vec3(&o["size"], 0.);
                hover = delta.x.abs() < w / 2. && delta.y.abs() < h / 2.;
                if hover && s.down && !self.down {
                    self.hide = !self.hide
                }
            }
            if val(&o["origin"]["scriptproperties"]["isMovable"]) == true {
                if s.down
                    && !self.down
                    && (delta - self.offset)
                        .abs()
                        .cmplt(Vec2::new(360., 155.))
                        .all()
                {
                    self.drag = Some(delta - self.offset)
                }
                if let Some(d) = self.drag {
                    if s.down {
                        self.offset = delta - d
                    } else {
                        self.drag = None
                    }
                }
            }
        }
        self.fade = (self.fade + if self.hide { -s.dt } else { s.dt }).clamp(0., 1.);
        self.hover += (hover as u8 as f32 - self.hover) * (s.dt * 6.).min(1.);
        self.down = s.down;
    }
    fn transform(&self, objs: &[V], o: &V, s: &State, depth: u8) -> Transform {
        let mut pos = vec3(&o["origin"], 0.);
        let mut scale = vec3(&o["scale"], 1.);
        let mut r = vec3(&o["angles"], 0.)[2];
        let prop = &o["origin"]["scriptproperties"];
        let size = &o["scale"]["scriptproperties"];
        for (i, k) in ["x", "y"].into_iter().enumerate() {
            pos[i] = num(&prop[k], pos[i] / [3840., 2160.][i]) * [3840., 2160.][i];
            scale[i] = num(&size[k], scale[i]);
        }
        if val(&prop["isMovable"]) == true {
            pos[0] += self.offset.x;
            pos[1] += self.offset.y
        }
        let script = string(&o["angles"]["script"]);
        if script.contains("audioBuffer") {
            let bin = script
                .split_once("let sourceFrequency =")
                .and_then(|(_, tail)| tail.split(';').next()?.trim().parse::<usize>().ok())
                .unwrap_or(1)
                .min(15);
            let degrees =
                self.audio[bin].max(0.005) * if script.contains("* -30") { -30. } else { 30. };
            r -= degrees.to_radians();
        }
        let mut alpha = num(&o["alpha"], 1.);
        let anim = &o["alpha"]["animation"];
        let keys = arr(&anim["c0"]);
        let f = s.time * num(&anim["options"]["fps"], 30.);
        if let Some(last) = keys.last() {
            alpha = num(&last["value"], alpha);
            for pair in keys.windows(2) {
                let lo = num(&pair[0]["frame"], 0.);
                let hi = num(&pair[1]["frame"], 0.);
                if f <= hi {
                    let a = num(&pair[0]["value"], 0.);
                    alpha = a
                        + (num(&pair[1]["value"], 0.) - a)
                            * ((f - lo) / (hi - lo).max(1.)).clamp(0., 1.);
                    break;
                }
            }
        }
        if val(&o["visible"]) == false {
            alpha = 0.
        }
        if string(&o["alpha"]["script"]).contains("cursorClick") {
            alpha *= self.fade;
            let k = 1. + (num(&size["hoScale"], 1.) - 1.) * self.hover;
            scale[0] *= k;
            scale[1] *= k
        }
        let mut mat = Affine2::from_scale_angle_translation(
            Vec2::new(scale[0], scale[1]),
            r,
            Vec2::new(pos[0], pos[1]),
        );
        if depth < 24
            && let Some(parent) = o["parent"].as_i64()
            && let Some(p) = objs.iter().find(|p| id(p) == parent)
        {
            let a = self.transform(objs, p, s, depth + 1);
            mat = a.mat * mat;
            if p["alpha"]["animation"].is_object() || p["visible"] == false {
                alpha *= a.alpha;
            }
        }
        Transform { mat, alpha }
    }
}
struct Label {
    font: FontArc,
    last: String,
    tex: Option<Tex>,
}
impl Label {
    fn draw(&mut self, g: &mut Gpu, o: &V, tr: Transform) -> R<()> {
        let now = Local::now();
        let prop = &o["text"]["scriptproperties"];
        let fmt = match id(o) {
            348 => "%H:%M",
            349 => "%p",
            351 => "%A",
            354 => "%B",
            356 => "%d.%m.%Y",
            99 | 621 => {
                if val(&prop["use24hFormat"]) == true {
                    "%H:%M"
                } else {
                    "%I:%M"
                }
            }
            100 | 619 => "%A",
            101 => "%-d %b %Y",
            622 => "%p",
            623 => "%-d %b",
            _ => return Ok(()),
        };
        let mut text = now.format(fmt).to_string();
        if id(o) == 99 {
            text = format!("-{text}-");
        }
        if id(o) == 100 {
            text = text
                .chars()
                .map(|c| c.to_string())
                .collect::<Vec<_>>()
                .join(" ");
        }
        if matches!(id(o), 100 | 101 | 351 | 354) {
            text = text.to_uppercase()
        }
        if text != self.last {
            let font = self.font.as_scaled(
                num(&o["pointsize"], 32.)
                    * match id(o) {
                        100 => 5.3,
                        101 => 6.,
                        621 => 5.2,
                        _ => 4.6,
                    },
            );
            let width = (font.height() * 18.) as u32;
            let height = (font.height() * 1.5) as u32;
            let mut img = image::RgbaImage::new(width, height);
            let total = text
                .chars()
                .map(|ch| font.h_advance(font.glyph_id(ch)))
                .sum::<f32>();
            let mut x = (width as f32 - total) / 2.;
            for ch in text.chars() {
                let mut glyph = font.scaled_glyph(ch);
                glyph.position = ab_glyph::point(x, font.ascent() + font.height() * 0.2);
                x += font.h_advance(glyph.id);
                if let Some(outline) = font.outline_glyph(glyph) {
                    let b = outline.px_bounds();
                    outline.draw(|i, j, a| {
                        let x = b.min.x as i32 + i as i32;
                        let y = b.min.y as i32 + j as i32;
                        if let Some(p) = img.get_pixel_mut_checked(x as _, y as _) {
                            *p = image::Rgba([255, 255, 255, (a * 255.) as u8])
                        }
                    })
                }
            }
            self.tex = Some(g.image(&format!("clock{}", id(o)), &img, false)?);
            self.last = text
        }
        if let Some(t) = self.tex {
            let (scale, r, mut p) = tr.mat.to_scale_angle_translation();
            if o["verticalalign"] == "bottom" {
                p.y += num(&o["pointsize"], 32.) * scale.y * 2.2;
            }
            g.paint(
                t,
                &quad(p.x, p.y, t.w as f32 * scale.x, t.h as f32 * scale.y, r),
                &[],
                {
                    let gain = num(&o["brightness"], 1.).min(1.);
                    [gain, gain, gain, tr.alpha]
                },
                1,
            )
        }
        Ok(())
    }
}
enum Layer {
    Image {
        source: Tex,
        footprint: (i32, i32),
        full: bool,
        add: bool,
        passes: Vec<fx::Pass>,
        rig: Option<rig::Rig>,
    },
    Particles(particles::System),
    Text(Label),
}
pub struct Scene {
    pub(super) dance: Option<dance::Dance>,
    objects: Vec<V>,
    layers: Vec<(usize, Layer)>,
    scripts: Scripts,
    settings: V,
    pan: Vec2,
    pub music: Option<(PathBuf, f32)>,
    pub reactive: bool,
}
impl Scene {
    pub fn open(g: &mut Gpu, dir: &Path) -> R<Self> {
        Self::from_resources(g, dir, json(&dir.join("resources.json"))?)
    }

    pub fn open_coast(g: &mut Gpu, path: &Path) -> R<Self> {
        let mut pkg = crate::scene::Package::open(path)?;
        if !pkg.has_coast() {
            return Err("Unsupported scene effect".into());
        }
        let mut resources = serde_json::json!({});
        for name in [
            "scene.json",
            "models/shiokaze_coast.json",
            "materials/shiokaze_coast.json",
            "effects/shiokaze/effect.json",
            "materials/effects/shiokaze.json",
            "shaders/effects/shiokaze_ultra.vert",
            "shaders/effects/shiokaze_ultra.frag",
        ] {
            let bytes = pkg.get(name)?.ok_or_else(|| format!("Missing {name}"))?;
            resources[name] = if name.ends_with(".json") {
                serde_json::from_slice(&bytes).map_err(err)?
            } else {
                V::String(String::from_utf8(bytes).map_err(err)?)
            };
        }
        for suffix in ["coast", "wind", "drift", "tide", "zones", "signs", "quay"] {
            let key = format!("shiokaze_{suffix}");
            let (w, h, reader) = pkg.raw_rgba(&format!("materials/{key}.tex"))?;
            g.upload_rgba(&key, reader, w, h)?;
        }
        Self::from_resources(g, path.parent().ok_or("No project folder")?, resources)
    }

    fn configure(dir: &Path, d: &mut V) -> R<V> {
        let mut project = json(&dir.join("project.json"))?;
        crate::preferences::CURRENT.with_borrow(|p| {
            if let Some(values) = p.props.as_object() {
                for (k, v) in values {
                    if let Some(entry) = project["general"]["properties"].get_mut(k) {
                        entry["value"] = v.clone();
                    }
                }
            }
        });
        fn bind(v: &mut V, props: &V) {
            match v {
                V::Array(a) => {
                    for x in a {
                        bind(x, props)
                    }
                }
                V::Object(obj) => {
                    if let Some(binding) = obj.get("user").and_then(V::as_object)
                        && let Some(key) = binding.get("name").and_then(V::as_str)
                        && key == "background"
                        && let Some(value) = props[key]["value"].as_str()
                        && let Some(condition) = binding.get("condition").and_then(V::as_str)
                        && obj.get("value").is_some_and(V::is_boolean)
                    {
                        obj.insert("value".to_string(), V::Bool(value == condition));
                    }
                    if let Some(k) = obj.get("user").and_then(V::as_str)
                        && let Some(value) = props[k].get("value")
                        && let Some(old) = obj.get_mut("value")
                    {
                        if old.is_string()
                            && value.is_number()
                            && old
                                .as_str()
                                .is_some_and(|x| x.split_whitespace().count() == 3)
                        {
                            *old = V::String(format!("{value} {value} {value}"));
                        } else if std::mem::discriminant(value) == std::mem::discriminant(old) {
                            *old = value.clone()
                        }
                    }
                    for x in obj.values_mut() {
                        bind(x, props)
                    }
                }
                _ => {}
            }
        }
        bind(&mut d["scene.json"], &project["general"]["properties"]);
        let props = &project["general"]["properties"];
        if d["materials/action_00.tex"].is_string() && props["background"]["value"] == "bar" {
            for o in d["scene.json"]["objects"]
                .as_array_mut()
                .ok_or("Missing layers")?
            {
                match id(o) {
                    1 | 2 => o["visible"] = false.into(),
                    136 | 139..=148 | 160 | 166..=168 => o["visible"] = true.into(),
                    _ => {}
                }
            }
        }
        Ok(project)
    }
    fn dance_music(dir: &Path, d: &V, objs: &[V], props: &V) -> R<Option<(PathBuf, f32)>> {
        if let Some(track) = props["music"]["value"].as_str().filter(|v| *v != "off") {
            let script = objs
                .iter()
                .find(|o| o["image"] == "models/mode_anchor.json")
                .map(|o| string(&o["angles"]["script"]))
                .unwrap_or("");
            if let Some((_, json)) = script.split_once("const MUSIC_FILES=")
                && let Some(Ok(songs)) = serde_json::Deserializer::from_str(json)
                    .into_iter::<V>()
                    .next()
                && let Some(file) = songs[track].as_str().and_then(|k| d[k].as_str())
            {
                return Ok(Some((
                    local(dir, file)?,
                    num(&props["musicvolume"], 100.) * 0.01,
                )));
            }
        }
        Ok(None)
    }

    fn from_resources(g: &mut Gpu, dir: &Path, mut d: V) -> R<Self> {
        let project = Self::configure(dir, &mut d)?;
        let props = &project["general"]["properties"];
        let objs = arr(&d["scene.json"]["objects"]);
        let mut layers = vec![];
        let mut music = None;
        let mut files = if objs.iter().any(|o| !o["text"].is_null())
            && !d
                .as_object()
                .is_some_and(|m| m.keys().any(|k| k.starts_with("fonts/")))
        {
            crate::scene::Package::open(&dir.join("scene.pkg")).ok()
        } else {
            None
        };
        // A clock may use the same multi-megabyte typeface for every label.
        let mut fonts: HashMap<&str, FontArc> = HashMap::new();
        for (i, o) in objs.iter().enumerate() {
            if !visible(objs, o) {
                continue;
            }
            if let Some(file) = o["sound"][0].as_str() {
                if let Some(track) = d[file].as_str()
                    && (o["startsilent"] != true
                        || (file == "sounds/typing_in_the_room.mp3"
                            && project["general"]["properties"]["bgm"]["value"] != false))
                {
                    music = Some((local(dir, track)?, num(&o["volume"], 1.)))
                }
                continue;
            }
            if !o["text"].is_null() {
                let font_key = string(&o["font"]);
                let font = fonts.get(font_key).cloned().or_else(|| {
                    d[font_key]
                        .as_str()
                        .and_then(|name| std::fs::read(local(dir, name).ok()?).ok())
                        .and_then(|bytes| FontArc::try_from_vec(bytes).ok())
                        .or_else(|| {
                            files
                                .as_mut()?
                                .get(string(&o["font"]))
                                .ok()
                                .flatten()
                                .and_then(|b| FontArc::try_from_vec(b).ok())
                        })
                        .or_else(|| {
                            [
                                "C:/Windows/Fonts/segoeui.ttf",
                                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
                                "/usr/share/fonts/TTF/DejaVuSans.ttf",
                            ]
                            .iter()
                            .find_map(|p| FontArc::try_from_vec(std::fs::read(p).ok()?).ok())
                        })
                });
                if let Some(font) = font {
                    fonts.entry(font_key).or_insert_with(|| font.clone());
                    layers.push((
                        i,
                        Layer::Text(Label {
                            font,
                            last: String::new(),
                            tex: None,
                        }),
                    ))
                }
                continue;
            }
            if let Some(k) = o["particle"].as_str() {
                if !crate::preferences::CURRENT.with_borrow(|o| o.particles) {
                    continue;
                }
                if !d[k].is_null() {
                    layers.push((
                        i,
                        Layer::Particles(particles::System::new(g, dir, &d, &d[k])?),
                    ))
                }
                continue;
            }
            let Some(path) = o["image"].as_str() else {
                continue;
            };
            let full =
                path.ends_with("/fullscreenlayer.json") || path.ends_with("/projectlayer.json");
            let add = path.ends_with("/composelayer.json");
            let model = &d[path];
            let mat = &d[string(&model["material"])]["passes"][0];
            if path.contains("/solid")
                && o["colorBlendMode"].is_null()
                && arr(&o["effects"]).is_empty()
                && o["alpha"]["animation"].is_null()
            {
                continue;
            }
            // Allocate once from the authored transform. Animated scale and
            // pointer hover must not create a different framebuffer every tick.
            let basis = Scripts::default()
                .transform(objs, o, &State::default(), 0)
                .mat
                .matrix2;
            let [lw, lh, _] = vec3(&o["size"], 0.);
            let footprint = (
                (lw * basis.x_axis.length() * g.screen.w as f32 / 3840.).ceil() as i32,
                (lh * basis.y_axis.length() * g.screen.h as f32 / 2160.).ceil() as i32,
            );
            let source = if full {
                // Replaced with the captured scene when this layer draws.
                g.screen
            } else if add {
                // Procedural layers need opaque black input. A single texel
                // gives uniform samples without a canvas-sized blank attachment.
                fx::load(g, dir, &d, "util/black")?
            } else if path.contains("/solid") {
                fx::load(g, dir, &d, "util/white")?
            } else {
                let name = mat["textures"][0]
                    .as_str()
                    .unwrap_or(path.trim_start_matches("models/").trim_end_matches(".json"));
                fx::load(g, dir, &d, name)?
            };
            let rig = if let Some(file) = d[string(&model["puppet"])].as_str() {
                Some(rig::Rig::read(&local(dir, file)?, &o["animationlayers"])?)
            } else {
                None
            };
            let passes = if crate::preferences::CURRENT.with_borrow(|o| o.post) {
                fx::passes(g, dir, &d, o)?
            } else {
                vec![]
            };
            layers.push((
                i,
                Layer::Image {
                    source,
                    footprint,
                    full,
                    add,
                    passes,
                    rig,
                },
            ))
        }
        let dance = dance::Dance::open(dir, &d, objs)?;
        if dance.is_some() {
            music = Self::dance_music(dir, &d, objs, props)?.or(music);
        }
        let reactive = dance.is_some()
            || layers.iter().any(|(index, layer)| {
                let o = &objs[*index];
                string(&o["instanceoverride"]["rate"]["script"]).contains("audioBuffer")
                    || o["visible"]["scriptproperties"]["barWidth"].is_number()
                    || string(&o["angles"]["script"]).contains("audioBuffer")
                    || matches!(layer,Layer::Image{passes,..} if passes.iter().any(fx::Pass::audio))
            });
        // Move the bound object tree, including large embedded scripts.
        let V::Array(objects) = d["scene.json"]["objects"].take() else {
            return Err("Missing layers".into());
        };
        Ok(Self {
            reactive,
            dance,
            objects,
            layers,
            scripts: Scripts {
                fade: 1.,
                audio: [0.1; 16],
                ..Default::default()
            },
            settings: d["scene.json"]["general"].take(),
            pan: Vec2::ZERO,
            music,
        })
    }
    pub fn cue(&mut self) -> Option<(PathBuf, f32)> {
        self.dance.as_mut()?.cue()
    }
    pub fn draw(&mut self, g: &mut Gpu, s: &State) -> R<()> {
        self.scripts.update(&self.objects, s);
        let a = &self.settings;
        if a["cameraparallax"] == true {
            let goal = -(Vec2::from_array(s.mouse) - Vec2::splat(0.5))
                * num(&a["cameraparallaxamount"], 0.)
                * num(&a["cameraparallaxmouseinfluence"], 1.);
            self.pan +=
                (goal - self.pan) * (s.dt / num(&a["cameraparallaxdelay"], 0.1).max(0.02)).min(1.);
        }
        g.clear(vec3(&a["clearcolor"], 0.));
        let count = self.layers.len().max(1) as f32;
        let mut danced = false;
        for (order, (i, layer)) in self.layers.iter_mut().enumerate() {
            let o = &self.objects[*i];
            if !danced
                && id(o) == 143
                && let Some(dance) = &mut self.dance
            {
                dance.draw(g, s)?;
                danced = true;
            }
            let mut tr = self.scripts.transform(&self.objects, o, s, 0);
            if num(&self.settings["orthogonalprojection"]["width"], 3840.) == 1920. {
                tr.mat = Affine2::from_scale(Vec2::splat(2.)) * tr.mat;
            }
            if let Some(alpha) = self.dance.as_ref().and_then(|d| d.alpha(id(o) as i32)) {
                tr.alpha = alpha;
            }
            if tr.alpha <= 0. {
                continue;
            }
            match layer {
                Layer::Text(label) => label.draw(g, o, tr)?,
                Layer::Particles(p) => {
                    if crate::preferences::CURRENT.with_borrow(|v| v.particles) {
                        let mut tr = tr;
                        let depth = vec3(&o["parallaxDepth"], 1.);
                        tr.mat.translation +=
                            self.pan * Vec2::new(1920. * depth[0], 1080. * depth[1]);
                        p.draw(g, o, tr, s)?
                    }
                }
                Layer::Image {
                    source,
                    footprint,
                    full,
                    add,
                    passes,
                    rig,
                } => {
                    let src = if *full { g.capture()? } else { *source };
                    let t = if crate::preferences::CURRENT.with_borrow(|v| v.post) {
                        fx::apply(g, passes, src, id(o), s, *footprint)?
                    } else {
                        src
                    };
                    let [w, h, _] = vec3(&o["size"], 0.);
                    let [r, b, c] = vec3(&o["color"], 1.);
                    let mut mesh;
                    let mut rect;
                    let verts: &mut [Vertex] = if let Some(rig) = rig {
                        mesh = rig.pose(s.time)?;
                        &mut mesh
                    } else {
                        rect = QUAD.map(|[x, y, u, v]| [x * w / 2., -y * h / 2., u, v]);
                        &mut rect
                    };
                    let depth = vec3(&o["parallaxDepth"], 1.);
                    for v in verts.iter_mut() {
                        let p = tr.mat.transform_point2(Vec2::new(v[0], v[1]));
                        v[0] = p.x / 1920. - 1. + self.pan.x * depth[0];
                        v[1] = p.y / 1080. - 1. + self.pan.y * depth[1];
                    }
                    if o["image"] == "models/panels.json" {
                        for v in verts.iter_mut() {
                            v[2] -= s.time / 320.;
                            v[3] -= s.time / 320.;
                        }
                    }
                    let gain = num(&o["brightness"], 1.);
                    let color = [r * gain, b * gain, c * gain, tr.alpha];
                    if o["visible"]["scriptproperties"]["barWidth"].is_number() {
                        let x = tr.mat.translation.x;
                        let y = tr.mat.translation.y;
                        let props = &o["visible"]["scriptproperties"];
                        let dx = num(&props["originX"], 0.)
                            * if string(&o["visible"]["script"]).contains("origin.x -=") {
                                -1.
                            } else {
                                1.
                            };
                        let dy = num(&props["originY"], 0.);
                        let width = w * num(&props["barWidth"], 1.);
                        let height = h * num(&props["scaleY"], 1.);
                        let angle = num(&props["anglesY"], 0.).to_radians();
                        let mut bars = [[0.; 8]; 32 * 6];
                        let mut used = 0;
                        for j in 0..32 {
                            let length = height * s.band(j, 32);
                            if length <= 0.01 {
                                continue;
                            }
                            let offset = match string(&props["barAlignmentdir"]) {
                                "top" => -length * 0.5,
                                "bottom" => length * 0.5,
                                _ => 0.,
                            };
                            let vertices = quad(
                                x + j as f32 * dx,
                                y + j as f32 * dy + offset,
                                width,
                                length,
                                angle,
                            );
                            for k in [0, 1, 2, 2, 1, 3] {
                                let [x, y, u, v] = vertices[k];
                                bars[used] = [x, y, u, v, color[0], color[1], color[2], color[3]];
                                used += 1;
                            }
                        }
                        g.sprites(t, &bars[..used], 1);
                    } else if let Some(mode @ (3 | 6 | 11)) = o["colorBlendMode"].as_i64() {
                        g.blend_layer(t, verts, color, mode as f32)?;
                    } else {
                        if !*full
                            && !*add
                            && let Some(l) = &g.lighting
                        {
                            let z = (0.08
                                + 0.65 * (order + 1) as f32 / count
                                + 0.055 * depth[0].clamp(-1., 2.)
                                + vec3(&o["origin"], 0.)[2] / 3840.)
                                .clamp(0.01, 0.95);
                            l.layer(
                                g,
                                t,
                                verts,
                                rig.as_ref().map_or(&[], |m| m.indices.as_slice()),
                                tr.alpha,
                                z,
                                o["castshadow"] != false,
                            );
                        }
                        g.paint(
                            t,
                            if *full { &QUAD } else { verts },
                            rig.as_ref().map_or(&[], |m| m.indices.as_slice()),
                            color,
                            if *add { 2 } else { 1 },
                        )
                    }
                }
            }
        }
        if let Some(dance) = &mut self.dance {
            if !danced {
                dance.draw(g, s)?;
            }
            dance.foreground(g)?;
        }
        Ok(())
    }
}

#[test]
fn independent_angle_bands() {
    let mut scripts = Scripts::default();
    let mut state = State {
        dt: 1.,
        ..State::default()
    };
    state.spectrum[0][24] = 0.5;
    state.spectrum[1][24] = 0.5;
    scripts.update(&[], &state);
    let rotation = |band| {
        let o = serde_json::json!({"angles":{"script":format!("let sourceFrequency = {band}; audioBuffer * 30")}});
        scripts
            .transform(&[], &o, &state, 0)
            .mat
            .matrix2
            .x_axis
            .to_angle()
    };
    assert!((rotation(3) + 15f32.to_radians()).abs() < 0.0001);
    assert!(rotation(1).abs() < 0.003);
}

#[test]
fn nested_visibility() {
    let objects = serde_json::json!([{"id":7,"visible":{"user":"rain","value":false}},{"id":8,"parent":7},{"id":9,"parent":8},{"id":10,"parent":10}]);
    let all = arr(&objects);
    assert!(!visible(all, &all[2]));
    assert!(!visible(all, &all[3]));
    let mut enabled = objects.clone();
    enabled[0]["visible"]["value"] = true.into();
    assert!(visible(arr(&enabled), &enabled[2]));
}
#[test]
#[ignore = "private local scene"]
fn weather_switches() -> R<()> {
    let dir = &crate::folders::fixtures().join("Collection/3653641024");
    for (rain, drops) in [(false, false), (true, false), (false, true)] {
        crate::preferences::CURRENT.with_borrow_mut(|p| {
            p.props = if !rain && !drops {
                V::Null
            } else {
                serde_json::json!({"newproperty":rain,"newproperty1":drops})
            }
        });
        let mut gpu = Gpu::open()?;
        let scene = Scene::open(&mut gpu, dir)?;
        let active = |n| {
            scene
                .layers
                .iter()
                .any(|(i, _)| id(&scene.objects[*i]) == n)
        };
        assert!(active(27) && active(92) && active(619));
        assert_eq!(active(582), drops);
        let children: Vec<_> = scene
            .objects
            .iter()
            .filter(|o| o["parent"] == 566)
            .collect();
        assert_eq!(children.len(), 16);
        assert!(children.iter().all(|o| active(id(o)) == rain));
    }
    crate::preferences::CURRENT.with_borrow_mut(|p| p.props = V::Null);
    Ok(())
}

// The compact backend only accepts flat, static geometry with an optional
// scrolling UV, followed by the existing interactive animation director.
#[cfg(windows)]
impl Scene {
    pub(super) fn sprite_plan(dir: &Path) -> R<sprites::Plan> {
        let mut d = json(&dir.join("resources.json"))?;
        let project = Self::configure(dir, &mut d)?;
        let objs = arr(&d["scene.json"]["objects"]);
        let general = &d["scene.json"]["general"];
        if general["cameraparallax"] == true
            || num(&general["orthogonalprojection"]["width"], 3840.) != 1920.
        {
            return Err("Requires scene transforms".into());
        }
        let mut layers = Vec::new();
        for o in objs.iter().filter(|o| visible(objs, o)) {
            let model = string(&o["image"]);
            let scrolling = model == "models/panels.json";
            let anchor = model == "models/mode_anchor.json";
            if (!scrolling && !anchor && model != "models/shade.json")
                || !arr(&o["effects"]).is_empty()
                || !o["colorBlendMode"].is_null()
                || !o["parent"].is_null()
                || !o["sound"].is_null()
                || !o["particle"].is_null()
                || !o["text"].is_null()
                || !d[model]["puppet"].is_null()
                || o["alpha"].is_object()
                || o["origin"].is_object()
                || o["scale"].is_object()
                || (!anchor && o["angles"].is_object())
            {
                return Err("Requires scene passes".into());
            }
            let mat = &d[string(&d[model]["material"])]["passes"][0];
            let name = mat["textures"][0]
                .as_str()
                .ok_or("Missing sprite texture")?;
            let asset = &d[format!("materials/{name}.tex")];
            let path = local(dir, string(&asset["url"]))?;
            let (w, h) = image::image_dimensions(&path).map_err(err)?;
            if anchor {
                if (w, h) != (4, 4)
                    || image::open(&path)
                        .map_err(err)?
                        .into_rgba8()
                        .pixels()
                        .any(|p| p[3] != 0)
                {
                    return Err("Visible director layer".into());
                }
                continue;
            }
            if name != if scrolling { "panels" } else { "shade" }
                || (w, h) != fx::texture_size(w, h)
            {
                return Err("Requires nonstandard textures".into());
            }
            let tr = Scripts::default().transform(objs, o, &State::default(), 0);
            let mat = Affine2::from_scale(Vec2::splat(2.)) * tr.mat;
            let [lw, lh, _] = vec3(&o["size"], 0.);
            let vertices = QUAD.map(|[x, y, u, v]| {
                let p = mat.transform_point2(Vec2::new(x * lw / 2., -y * lh / 2.));
                [p.x / 1920. - 1., p.y / 1080. - 1., u, v]
            });
            let gain = num(&o["brightness"], 1.);
            let [r, g, b] = vec3(&o["color"], 1.);
            layers.push(sprites::Layer {
                path,
                w,
                h,
                vertices,
                tint: [r * gain, g * gain, b * gain, tr.alpha],
                scrolling,
            });
        }
        let dance = dance::Dance::open(dir, &d, objs)?.ok_or("No sprite director")?;
        let music = Self::dance_music(dir, &d, objs, &project["general"]["properties"])?;
        Ok(sprites::Plan {
            layers,
            dance,
            music,
            clear: vec3(&general["clearcolor"], 0.),
        })
    }
}
