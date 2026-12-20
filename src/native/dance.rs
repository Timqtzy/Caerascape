//! Playback of the multi-page TEXS0003 foreground animations.
//! Only the current page is resident on the GPU.
use super::*;
use std::fs;
struct Page {
    w: i32,
    h: i32,
    packed: std::ops::Range<usize>,
}
struct Frame {
    page: usize,
    uv: [f32; 4],
}
struct Sequence {
    bytes: Vec<u8>,
    pages: Vec<Page>,
    frames: Vec<Frame>,
}
impl Sequence {
    fn load(path: &Path) -> R<Self> {
        let bytes = fs::read(path).map_err(err)?;
        let word = |i: usize| -> R<usize> {
            Ok(u32::from_le_bytes(
                bytes
                    .get(i..i + 4)
                    .ok_or("Short animation")?
                    .try_into()
                    .unwrap(),
            ) as usize)
        };
        if bytes.get(46..54) != Some(b"TEXB0002")
            || word(18)? != 4
            || !(1..=128).contains(&word(55)?)
        {
            return Err("Unsupported animation sheet".into());
        }
        let mut pages = vec![];
        let mut at = 59;
        for _ in 0..word(55)? {
            let (w, h) = (word(at + 4)?, word(at + 8)?);
            if !(1..=8192).contains(&w)
                || !(1..=8192).contains(&h)
                || w % 4 != 0
                || h % 4 != 0
                || word(at)? != 1
                || word(at + 12)? != 1
                || word(at + 16)? != w * h
            {
                return Err("Invalid BC3 page".into());
            }
            let end = at + 24 + word(at + 20)?;
            pages.push(Page {
                w: w as _,
                h: h as _,
                packed: at + 24..end,
            });
            at = end;
        }
        if bytes.get(at..at + 8) != Some(b"TEXS0003") || !(1..=4096).contains(&word(at + 9)?) {
            return Err("Missing animation timeline".into());
        }
        let mut frames = vec![];

        for i in 0..word(at + 9)? {
            let j = at + 21 + i * 32;
            let f = |k| word(j + k).map(|n| f32::from_bits(n as u32));
            let page = word(j)?;
            let p = pages.get(page).ok_or("Bad animation page")?;
            let dt = f(4)?;
            if !(0.0001..=60.).contains(&dt) {
                return Err("Invalid frame duration".into());
            }

            frames.push(Frame {
                page,
                uv: [
                    (f(8)? + 0.5) / p.w as f32,
                    (f(12)? + 0.5) / p.h as f32,
                    (f(16)? - 1.) / p.w as f32,
                    (f(28)? - 1.) / p.h as f32,
                ],
            });
        }
        Ok(Self {
            bytes,
            pages,
            frames,
        })
    }
}
struct Action {
    id: usize,
    file: PathBuf,
    rect: [f32; 4],
}
#[derive(serde::Deserialize, Default)]
struct Pose {
    body: (usize, usize, f32, f32, bool),
    overlays: Vec<(usize, usize, f32, f32)>,
    alpha: [f32; 7],
    front: bool,
    sound: Option<(String, f32)>,
}
struct Overlay {
    id: usize,
    key: &'static str,
    size: [f32; 2],
    sequence: Sequence,
    page: Option<(usize, Tex)>,
}
pub struct Dance {
    pose: Pose,
    overlays: Vec<Overlay>,
    sounds: std::collections::HashMap<String, PathBuf>,
    actions: Vec<Action>,
    current: usize,
    sequence: Sequence,
    page: Option<(usize, Tex)>,
    down: bool,
    director: script::Script,
}
impl Dance {
    pub fn open(dir: &Path, d: &V, objs: &[V]) -> R<Option<Self>> {
        let Some(script) = objs
            .iter()
            .find(|o| o["image"] == "models/mode_anchor.json")
            .and_then(|o| o["angles"]["script"].as_str())
        else {
            return Ok(None);
        };
        let (_, data) = script
            .split_once("const BANK=")
            .ok_or("Missing action list")?;
        let bank = serde_json::Deserializer::from_str(data)
            .into_iter::<V>()
            .next()
            .ok_or("Missing action data")?
            .map_err(err)?;
        let mut actions = vec![];
        let mut properties = V::Object(Default::default());
        let project = json(&dir.join("project.json"))?;
        if let Some(props) = project["general"]["properties"].as_object() {
            for (k, p) in props {
                properties[k] = p["value"].clone();
            }
        }
        crate::preferences::CURRENT.with_borrow(|p| {
            if let Some(props) = p.props.as_object() {
                for (k, v) in props {
                    properties[k] = v.clone();
                }
            }
        });
        let layers: Vec<_> = objs
            .iter()
            .map(|o| serde_json::json!({"id":o["id"],"name":o["name"]}))
            .collect();
        let mut src = include_str!("director.js").to_owned();
        src.push_str(&format!(
            "\nfor(const o of {})thisScene.createLayer(o);\n",
            V::Array(layers)
        ));
        src.push_str(&script.replace("export function ", "function "));
        src.push_str(&format!(
            "\ninit(new Vec3());applyUserProperties({properties});"
        ));
        let director = script::Script::open(src)?;
        for id in 0..60 {
            let Some(file) = d[format!("materials/action_{id:02}.tex")].as_str() else {
                continue;
            };
            let b = numbers(&bank[id]["bbox"]);
            if b.len() != 4 {
                continue;
            }
            let k = 1110. / num(&bank[id]["source_canvas"][1], 1440.);
            actions.push(Action {
                id,
                file: local(dir, file)?,
                rect: [
                    1920. + (b[0] + b[2] - 2560.) * k,
                    2106. - (b[1] + b[3]) * k,
                    2. * (b[2] - b[0]) * k,
                    2. * (b[3] - b[1]) * k,
                ],
            });
        }
        let mut overlays = Vec::new();
        for (id, key) in [
            (161, "shared_cheer"),
            (162, "shared_drink"),
            (164, "player_snap"),
            (165, "player_wag"),
        ] {
            let path = dir.join(format!("{key}.tex"));
            if !path.is_file() {
                continue;
            }
            let o = objs
                .iter()
                .find(|o| o["id"] == id)
                .ok_or("Missing hand layer")?;
            let size = vec3(&o["size"], 1.);
            let scale = vec3(&o["scale"], 1.);
            overlays.push(Overlay {
                id,
                key,
                size: [size[0] * scale[0], size[1] * scale[1]],
                sequence: Sequence::load(&path)?,
                page: None,
            });
        }
        let mut sounds = std::collections::HashMap::new();
        for (name, value) in d.as_object().ok_or("Missing resources")? {
            if (name == "sounds/player_snap.ogg" || name.starts_with("sounds/fp_voice_"))
                && let Some(file) = value.as_str()
            {
                sounds.insert(name.clone(), local(dir, file)?);
            }
        }
        let sequence = Sequence::load(&actions.first().ok_or("No foreground animation")?.file)?;
        Ok(Some(Self {
            pose: Pose::default(),
            overlays,
            sounds,
            actions,
            current: 0,
            sequence,
            page: None,
            down: false,
            director,
        }))
    }
    pub fn draw(&mut self, g: &mut Gpu, s: &State) -> R<()> {
        let tap = s.down && !self.down;
        self.down = s.down;
        let bins = |ch: usize| {
            s.spectrum[ch]
                .chunks_exact(4)
                .map(|b| b.iter().sum::<f32>() * 0.25)
                .collect::<Vec<_>>()
        };
        let pose: Option<Pose> = self.director.tick(serde_json::json!([
            s.time,
            s.dt,
            s.mouse[0] * 1920.,
            s.mouse[1] * 1080.,
            tap,
            bins(0),
            bins(1)
        ]))?;
        self.pose = pose.unwrap_or_default();
        if self.pose.front {
            return Ok(());
        }
        self.body(g)
    }
    pub fn alpha(&self, id: i32) -> Option<f32> {
        [145, 146, 147, 166, 167, 168, 160]
            .iter()
            .position(|&i| i == id)
            .map(|i| self.pose.alpha[i])
    }
    pub fn cue(&mut self) -> Option<(PathBuf, f32)> {
        let (key, gain) = self.pose.sound.take()?;
        Some((self.sounds.get(&key)?.clone(), gain.clamp(0., 1.)))
    }
    pub fn foreground(&mut self, g: &mut Gpu) -> R<()> {
        if self.pose.front {
            self.body(g)?;
        }
        for part in &mut self.overlays {
            if let Some(&(_, frame, x, y)) = self.pose.overlays.iter().find(|v| v.0 == part.id) {
                paint(
                    g,
                    &part.sequence,
                    &mut part.page,
                    part.key,
                    frame,
                    [x * 2., y * 2., part.size[0] * 2., part.size[1] * 2.],
                    false,
                )?;
            } else if part.page.take().is_some() {
                g.release_image(part.key);
            }
        }
        Ok(())
    }
    fn body(&mut self, g: &mut Gpu) -> R<()> {
        let (id, index, x, y, mirror) = self.pose.body;
        if self.actions[self.current].id != id {
            self.current = self
                .actions
                .iter()
                .position(|a| a.id == id)
                .ok_or_else(|| format!("Unknown action {id}"))?;
            self.sequence = Sequence::load(&self.actions[self.current].file)?;
            self.page = None;
        }
        let [_, _, w, h] = self.actions[self.current].rect;
        paint(
            g,
            &self.sequence,
            &mut self.page,
            "action-page",
            index,
            [2. * x, 2. * y, w, h],
            mirror,
        )
    }
}
fn paint(
    g: &mut Gpu,
    seq: &Sequence,
    page: &mut Option<(usize, Tex)>,
    key: &str,
    index: usize,
    [x, y, w, h]: [f32; 4],
    mirror: bool,
) -> R<()> {
    let frame = seq
        .frames
        .get(index)
        .ok_or_else(|| format!("Missing frame {index} in {key}"))?;
    if page.is_none_or(|(i, _)| i != frame.page) {
        let p = &seq.pages[frame.page];
        let bytes = lz4_flex::block::decompress(&seq.bytes[p.packed.clone()], (p.w * p.h) as usize)
            .map_err(err)?;
        if bytes.len() != (p.w * p.h) as usize {
            return Err("Short BC3 image".into());
        }
        *page = Some((frame.page, g.action_page(key, p.w, p.h, &bytes)?));
    }
    let mut v = quad(x, y, w, h, 0.);
    let [u, t, du, dv] = frame.uv;
    for a in &mut v {
        a[2] = u + (if mirror { 1. - a[2] } else { a[2] }) * du;
        a[3] = t + a[3] * dv;
    }
    g.paint(page.unwrap().1, &v, &[], [1.; 4], 1);
    Ok(())
}

#[test]
#[ignore = "private Workshop interaction test"]
fn new_action_pages() -> R<()> {
    let dir = Path::new("Caerascape-Native/Collection/3854448174");
    let d = json(&dir.join("resources.json"))?;
    let mut a = Dance::open(dir, &d, arr(&d["scene.json"]["objects"]))?.unwrap();
    let mut g = Gpu::open()?;
    let mut s = State::default();
    for action in &a.actions {
        let seq = Sequence::load(&action.file)?;
        for frame in &seq.frames {
            let [x, y, w, h] = frame.uv;
            assert!(x >= 0. && y >= 0. && w > 0. && h > 0. && x + w <= 1.001 && y + h <= 1.001);
        }
    }
    assert_eq!(a.actions.len(), 45);
    s.dt = 1. / 15.;
    s.mouse = [0.5, 0.52];
    let mut seen = std::collections::HashSet::new();
    for i in 0..180 {
        s.time = i as f32 / 15.;
        s.down = i == 60;
        s.spectrum = [[0.6; 128]; 2];
        a.draw(&mut g, &s)?;
        seen.insert(a.current);
    }
    assert!(seen.len() > 1);
    assert_eq!(g.pool.len(), 1);
    assert_eq!(a.overlays.len(), 4);
    crate::preferences::CURRENT
        .with_borrow_mut(|p| p.props = serde_json::json!({"background":"bar"}));
    let mut bar = Dance::open(dir, &d, arr(&d["scene.json"]["objects"]))?.unwrap();
    s.down = false;
    s.time = 0.;
    bar.draw(&mut g, &s)?;
    s.mouse = [214. / 1920., 376. / 1080.];
    s.time += s.dt;
    s.down = true;
    bar.draw(&mut g, &s)?;
    assert!(bar.alpha(166).unwrap() > 0.);
    for part in &bar.overlays {
        bar.pose.overlays.push((part.id, 0, 640., 450.));
    }
    bar.foreground(&mut g)?;
    assert_eq!(g.pool.len(), 5);
    crate::preferences::CURRENT.with_borrow_mut(|p| p.props = V::Null);
    Ok(())
}
