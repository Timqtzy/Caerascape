//! Playback of the multi-page TEXS0003 foreground animations.
//! Prefer individually compressed BC3 frames to multi-frame GPU pages on Windows.
use super::*;
use std::fs;
// Both graphics backends share the original director, timing, BC3 reads,
// UVs and overlay lifetime. Each backend owns textures indexed by layer.
pub(super) trait Sprites {
    fn update(&mut self, key: &str, w: i32, h: i32, blocks: &[u8]) -> R<()>;
    #[cfg(windows)]
    const STREAM: bool = false;
    #[cfg(windows)]
    fn update_bands(&mut self, _key: &str, _w: u32, _h: u32, _packed: &[u8]) -> R<()> {
        unreachable!()
    }
    fn paint_frame(&self, key: &str, verts: &[Vertex; 4]) -> R<()>;
    fn release(&mut self, key: &str);
}
impl Sprites for Gpu {
    fn update(&mut self, key: &str, w: i32, h: i32, blocks: &[u8]) -> R<()> {
        self.action_page(key, w, h, blocks).map(|_| ())
    }
    fn paint_frame(&self, key: &str, verts: &[Vertex; 4]) -> R<()> {
        let t = *self.pool.get(key).ok_or("Missing animation texture")?;
        self.paint(t, verts, &[], [1.; 4], 1);
        Ok(())
    }
    fn release(&mut self, key: &str) {
        self.release_image(key);
    }
}
struct Page {
    w: i32,
    h: i32,
    packed: std::ops::Range<usize>,
}
struct Frame {
    page: usize,
    uv: [f32; 4],
}
#[derive(Default)]
struct Sequence {
    #[cfg(windows)]
    file: Option<fs::File>,
    #[cfg(windows)]
    bands: bool,
    bytes: Vec<u8>,
    pages: Vec<Page>,
    frames: Vec<Frame>,
}
impl Sequence {
    fn load(path: &Path) -> R<Self> {
        #[cfg(windows)]
        if !cfg!(test) || std::env::var_os("CAERASCAPE_FRAME_CACHE").is_some() {
            let root = crate::data_dir().join("bc3-v2");
            let hash = crate::scene::texture_hash(path).map_err(err)?;
            let cache_path = root.join(format!("{hash:016x}"));
            if let Ok(file) = fs::File::open(&cache_path)
                && let Ok(cache) = Self::read_cache(file)
            {
                return Ok(cache);
            }
            let original = Self::parse(fs::read(path).map_err(err)?)?;
            if let Some(cache) = original.split_frames() {
                if fs::create_dir_all(&root).is_ok()
                    && cache.write_cache(&cache_path).is_ok()
                    && let Ok(file) = fs::File::open(&cache_path)
                    && let Ok(index) = Self::read_cache(file)
                {
                    return Ok(index);
                }
                return Ok(cache);
            }
            return Ok(original);
        }
        Self::parse(fs::read(path).map_err(err)?)
    }
    fn parse(bytes: Vec<u8>) -> R<Self> {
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
            #[cfg(windows)]
            file: None,
            #[cfg(windows)]
            bands: false,
            bytes,
            pages,
            frames,
        })
    }
}
#[cfg(windows)]
impl Sequence {
    // A BC3 block covers 4x4 pixels in 16 bytes. Copy complete blocks, without
    // decoding or re-encoding a single color or alpha value.
    fn split_frames(&self) -> Option<Self> {
        if self.frames.len() > 256 {
            return None;
        }
        let mut result = Self {
            bands: true,
            ..Self::default()
        };
        let mut last = None;
        let mut sheet = vec![];
        for f in &self.frames {
            let p = &self.pages[f.page];
            if last != Some(f.page) {
                let n = (p.w * p.h) as usize;
                sheet = lz4_flex::block::decompress(self.bytes.get(p.packed.clone())?, n).ok()?;
                if sheet.len() != n {
                    return None;
                }
                last = Some(f.page);
            }
            let [u, v, du, dv] = f.uv;
            let mut rect = [0usize; 4];
            for (dst, value) in rect.iter_mut().zip([
                u * p.w as f32 - 0.5,
                v * p.h as f32 - 0.5,
                du * p.w as f32 + 1.,
                dv * p.h as f32 + 1.,
            ]) {
                if !value.is_finite()
                    || !(0.0..=8192.).contains(&value)
                    || (value - value.round()).abs() > 0.001
                    || value.round() as usize % 4 != 0
                {
                    return None;
                }
                *dst = value.round() as usize;
            }
            let [x, y, w, h] = rect;
            if w == 0 || h == 0 || x + w > p.w as usize || y + h > p.h as usize {
                return None;
            }
            let mut raw = Vec::with_capacity(w * h);
            for row in (y..y + h).step_by(4) {
                let start = row * p.w as usize + x * 4;
                raw.extend_from_slice(&sheet[start..start + w * 4]);
            }
            let start = result.bytes.len();
            for band in raw.chunks(band_size(w)) {
                let packed = lz4_flex::block::compress(band);
                result
                    .bytes
                    .extend_from_slice(&(packed.len() as u32).to_le_bytes());
                result.bytes.extend_from_slice(&packed);
                if result.bytes.len() > 16 * 1024 * 1024 {
                    return None;
                }
            }
            result.push_frame(w, h, start..result.bytes.len());
        }
        Some(result)
    }
    fn push_frame(&mut self, w: usize, h: usize, packed: std::ops::Range<usize>) {
        let (a, b) = (1. / w as f32, 1. / h as f32);
        self.frames.push(Frame {
            page: self.pages.len(),
            uv: [0.5 * a, 0.5 * b, 1. - a, 1. - b],
        });
        self.pages.push(Page {
            w: w as _,
            h: h as _,
            packed,
        });
    }
    fn write_cache(&self, path: &Path) -> std::io::Result<()> {
        use std::io::Write;
        let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
        let mut file = fs::File::create_new(&tmp)?;
        let result = (|| {
            file.write_all(&(self.pages.len() as u32).to_le_bytes())?;
            for p in &self.pages {
                for v in [p.w as u32, p.h as u32, p.packed.len() as u32] {
                    file.write_all(&v.to_le_bytes())?;
                }
                file.write_all(&self.bytes[p.packed.clone()])?;
            }
            drop(file);
            fs::rename(&tmp, path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result
    }
    // Keep only offsets. Read a compressed frame when the director selects it.
    fn read_cache(mut file: fs::File) -> R<Self> {
        use std::io::{Read, Seek, SeekFrom};
        let size = file.metadata().map_err(err)?.len();
        if size > 17 * 1024 * 1024 {
            return Err("Oversize animation cache".into());
        }
        let mut header = [0u8; 12];
        file.read_exact(&mut header[..4]).map_err(err)?;
        let n = u32::from_le_bytes(header[..4].try_into().unwrap());
        if !(1..=256).contains(&n) {
            return Err("Invalid frame count".into());
        }
        let mut out = Self::default();
        let mut pos = 4;
        for _ in 0..n {
            file.read_exact(&mut header).map_err(err)?;
            let word = |i: usize| u32::from_le_bytes(header[i..i + 4].try_into().unwrap()) as usize;
            let (w, h, len) = (word(0), word(4), word(8));
            pos += 12;
            if ![w, h]
                .into_iter()
                .all(|x| (4..=8192).contains(&x) && x % 4 == 0)
                || len == 0
                || pos + len > size as usize
            {
                return Err("Invalid frame".into());
            }
            out.push_frame(w, h, pos..pos + len);
            pos += len;
            file.seek(SeekFrom::Start(pos as u64)).map_err(err)?;
        }
        out.bands = true;
        out.file = Some(file);
        Ok(out)
    }
}
// Keep a whole number of BC3 block rows in each independent LZ4 record.
// The mapped GPU destination may have write-combined memory, so decompress
// into cacheable memory and only ever write the mapped texture.
#[cfg(windows)]
fn band_size(width: usize) -> usize {
    let pitch = width * 4;
    (65536 / pitch) * pitch
}
#[cfg(windows)]
pub(super) fn decode_bands(
    w: u32,
    h: u32,
    mut packed: &[u8],
    mut write: impl FnMut(usize, &[u8]),
) -> R<()> {
    if w == 0 || w > 8192 || h == 0 || h > 8192 || w % 4 != 0 || h % 4 != 0 {
        return Err("Invalid BC3 dimensions".into());
    }
    let size = (w * h) as usize;
    let stride = band_size(w as usize);
    let mut scratch = [0u8; 65536];
    for offset in (0..size).step_by(stride) {
        let (len, rest) = packed.split_at_checked(4).ok_or("Missing BC3 band")?;
        let (data, rest) = rest
            .split_at_checked(u32::from_le_bytes(len.try_into().unwrap()) as usize)
            .ok_or("Short BC3 band")?;
        let dst = &mut scratch[..stride.min(size - offset)];
        if lz4_flex::block::decompress_into(data, dst).map_err(err)? != dst.len() {
            return Err("Invalid BC3 band".into());
        }
        write(offset, dst);
        packed = rest;
    }
    if !packed.is_empty() {
        return Err("Unexpected BC3 data".into());
    }
    Ok(())
}
#[cfg(windows)]
impl Sequence {
    fn packed<'a>(&'a self, p: &Page, buf: &'a mut Vec<u8>) -> R<&'a [u8]> {
        use std::io::{Read, Seek, SeekFrom};
        let Some(mut file) = self.file.as_ref() else {
            return Ok(&self.bytes[p.packed.clone()]);
        };
        if buf.len() < p.packed.len() {
            buf.reserve_exact(p.packed.len() - buf.len());
            buf.resize(p.packed.len(), 0);
        }
        let dst = &mut buf[..p.packed.len()];
        file.seek(SeekFrom::Start(p.packed.start as u64))
            .map_err(err)?;
        file.read_exact(dst).map_err(err)?;
        Ok(dst)
    }
}
// Body and overlays upload sequentially, so one scratch pair suffices.
// Large fallback sheets must not set the retained capacity for the whole scene.
#[derive(Default)]
struct FrameBuffer {
    #[cfg(windows)]
    packed: Vec<u8>,
    blocks: Vec<u8>,
}
impl FrameBuffer {
    fn decode(&mut self, seq: &Sequence, p: &Page) -> R<&[u8]> {
        #[cfg(windows)]
        let data = seq.packed(p, &mut self.packed)?;
        #[cfg(not(windows))]
        let data = &seq.bytes[p.packed.clone()];
        let size = (p.w * p.h) as usize;
        if self.blocks.len() < size {
            self.blocks.reserve_exact(size - self.blocks.len());
            self.blocks.resize(size, 0);
        }
        let dst = &mut self.blocks[..size];
        #[cfg(windows)]
        if seq.bands {
            decode_bands(p.w as _, p.h as _, data, |offset, band| {
                dst[offset..offset + band.len()].copy_from_slice(band)
            })?;
            return Ok(dst);
        }
        if lz4_flex::block::decompress_into(data, dst).map_err(err)? != size {
            return Err("Short BC3 image".into());
        }
        Ok(dst)
    }
    fn upload<S: Sprites>(&mut self, g: &mut S, key: &str, seq: &Sequence, p: &Page) -> R<()> {
        let oversized = p.w * p.h > 4 * 1024 * 1024 || p.packed.len() > 512 * 1024;
        if oversized {
            *self = Self::default();
        }
        #[cfg(windows)]
        if S::STREAM && seq.bands && p.packed.len() <= 512 * 1024 {
            return g.update_bands(key, p.w as _, p.h as _, seq.packed(p, &mut self.packed)?);
        }
        let result = self
            .decode(seq, p)
            .and_then(|bytes| g.update(key, p.w, p.h, bytes));
        if oversized {
            *self = Self::default();
        }
        result
    }
}
#[cfg(all(test, windows))]
impl Sequence {
    fn decode(&self, p: &Page) -> R<Vec<u8>> {
        let mut scratch = FrameBuffer::default();
        scratch.decode(self, p)?;
        Ok(scratch.blocks)
    }
}
struct Action {
    // Only file-backed offsets are retained when an action is inactive.
    #[cfg(windows)]
    index: Option<Sequence>,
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
    page: Option<usize>,
}
pub struct Dance {
    scratch: FrameBuffer,
    pose: Pose,
    overlays: Vec<Overlay>,
    sounds: std::collections::HashMap<String, PathBuf>,
    actions: Vec<Action>,
    current: usize,
    sequence: Sequence,
    page: Option<usize>,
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
                #[cfg(windows)]
                index: None,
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
            scratch: FrameBuffer::default(),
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
    pub fn draw(&mut self, g: &mut impl Sprites, s: &State) -> R<()> {
        let tap = s.down && !self.down;
        self.down = s.down;
        // Serialize directly from fixed arrays. Preserve the f64 numbers the
        // previous serde_json::Value representation passed to QuickJS.
        let bins = |ch: usize| -> [f64; 32] {
            std::array::from_fn(|i| {
                (s.spectrum[ch][4 * i..4 * i + 4].iter().sum::<f32>() * 0.25) as f64
            })
        };
        let pose: Option<Pose> = self.director.tick((
            s.time as f64,
            s.dt as f64,
            (s.mouse[0] * 1920.) as f64,
            (s.mouse[1] * 1080.) as f64,
            tap,
            bins(0),
            bins(1),
        ))?;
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
    pub fn foreground(&mut self, g: &mut impl Sprites) -> R<()> {
        if self.pose.front {
            self.body(g)?;
        }
        for part in &mut self.overlays {
            if let Some(&(_, frame, x, y)) = self.pose.overlays.iter().find(|v| v.0 == part.id) {
                self.scratch.paint(
                    g,
                    &part.sequence,
                    &mut part.page,
                    part.key,
                    frame,
                    [x * 2., y * 2., part.size[0] * 2., part.size[1] * 2.],
                    false,
                )?;
            } else if part.page.take().is_some() {
                g.release(part.key);
            }
        }
        Ok(())
    }
    fn body(&mut self, g: &mut impl Sprites) -> R<()> {
        let (id, index, x, y, mirror) = self.pose.body;
        if self.actions[self.current].id != id {
            let next = self
                .actions
                .iter()
                .position(|a| a.id == id)
                .ok_or_else(|| format!("Unknown action {id}"))?;
            #[cfg(windows)]
            {
                let sequence = match self.actions[next].index.take() {
                    Some(index) => index,
                    None => Sequence::load(&self.actions[next].file)?,
                };
                let previous = std::mem::replace(&mut self.sequence, sequence);
                if previous.file.is_some() {
                    self.actions[self.current].index = Some(previous);
                }
            }
            #[cfg(not(windows))]
            {
                self.sequence = Sequence::load(&self.actions[next].file)?;
            }
            self.current = next;
            self.page = None;
        }
        let [_, _, w, h] = self.actions[self.current].rect;
        self.scratch.paint(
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
impl FrameBuffer {
    #[allow(clippy::too_many_arguments)]
    fn paint(
        &mut self,
        g: &mut impl Sprites,
        seq: &Sequence,
        page: &mut Option<usize>,
        key: &str,
        index: usize,
        [x, y, w, h]: [f32; 4],
        mirror: bool,
    ) -> R<()> {
        let frame = seq
            .frames
            .get(index)
            .ok_or_else(|| format!("Missing frame {index} in {key}"))?;
        if *page != Some(frame.page) {
            self.upload(g, key, seq, &seq.pages[frame.page])?;
            *page = Some(frame.page);
        }
        let mut v = quad(x, y, w, h, 0.);
        let [u, t, du, dv] = frame.uv;
        for a in &mut v {
            a[2] = u + (if mirror { 1. - a[2] } else { a[2] }) * du;
            a[3] = t + a[3] * dv;
        }
        g.paint_frame(key, &v)
    }
}
#[test]
#[ignore = "private local interaction test"]
fn new_action_pages() -> R<()> {
    let dir = &crate::folders::fixtures().join("Collection/3854448174");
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

#[cfg(windows)]
#[test]
fn cached_frames_preserve_blocks() -> R<()> {
    let blocks: Vec<u8> = (0..128).collect();
    let mut original = Sequence {
        bytes: lz4_flex::block::compress(&blocks),
        frames: vec![Frame {
            page: 0,
            uv: [4.5 / 16., 0.5 / 8., 7. / 16., 7. / 8.],
        }],
        ..Default::default()
    };

    original.pages.push(Page {
        w: 16,
        h: 8,
        packed: 0..original.bytes.len(),
    });
    let cache = original.split_frames().unwrap();
    let path = std::env::temp_dir().join(format!("caera-frame-{}", std::process::id()));
    cache.write_cache(&path).map_err(err)?;
    let loaded = Sequence::read_cache(fs::File::open(&path).map_err(err)?)?;
    fs::remove_file(path).map_err(err)?;
    assert!(loaded.bytes.is_empty());
    assert_eq!(
        loaded.decode(&loaded.pages[0])?,
        [&blocks[16..48], &blocks[80..112]].concat()
    );
    Ok(())
}

#[cfg(windows)]
#[test]
#[ignore = "private TEX animations and Windows frame cache"]
fn all_cached_frames_match() -> R<()> {
    let dir = &crate::folders::fixtures().join("Collection/3854448174");
    let mut count = 0;
    for item in fs::read_dir(dir).map_err(err)? {
        let path = item.map_err(err)?.path();
        if crate::ext(&path) != "tex" {
            continue;
        }
        let original = Sequence::parse(fs::read(&path).map_err(err)?)?;
        let cached = original.split_frames().ok_or("Unable to split animation")?;
        assert_eq!(original.frames.len(), cached.frames.len());
        for (pi, page) in original.pages.iter().enumerate() {
            let raw = original.decode(page)?;
            for (i, f) in original
                .frames
                .iter()
                .enumerate()
                .filter(|(_, f)| f.page == pi)
            {
                let part = &cached.pages[i];
                let data = cached.decode(part)?;
                let x = (f.uv[0] * page.w as f32 - 0.5).round() as usize;
                let y = (f.uv[1] * page.h as f32 - 0.5).round() as usize;
                assert_eq!((f.uv[2] * page.w as f32 + 1.).round() as i32, part.w);
                assert_eq!((f.uv[3] * page.h as f32 + 1.).round() as i32, part.h);
                for (j, row) in data.chunks_exact(4 * part.w as usize).enumerate() {
                    let offset = (y + 4 * j) * page.w as usize + 4 * x;
                    assert!(row == &raw[offset..offset + row.len()]);
                }
                count += 1;
            }
        }
    }
    println!("Verified {count} frames");
    assert!(count > 700);
    Ok(())
}

#[test]
fn scratch_reuses_space_and_rejects_short_output() -> R<()> {
    let mut scratch = FrameBuffer::default();
    let mut seq = Sequence::default();
    for (w, val) in [(64, 7u8), (16, 0), (64, 151)] {
        let data = vec![val; w * 16];
        seq.bytes = lz4_flex::block::compress(&data);
        let page = Page {
            w: w as _,
            h: 16,
            packed: 0..seq.bytes.len(),
        };
        let before = scratch.blocks.as_ptr();
        let warm = !scratch.blocks.is_empty();
        assert_eq!(scratch.decode(&seq, &page)?, data);
        if warm {
            assert_eq!(before, scratch.blocks.as_ptr());
        }
    }
    let page = Page {
        w: 68,
        h: 16,
        packed: 0..seq.bytes.len(),
    };
    assert!(scratch.decode(&seq, &page).is_err());
    Ok(())
}
