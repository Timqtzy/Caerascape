use image::{Rgba, RgbaImage};
use serde_json::Value;
use std::{
    collections::HashMap,
    fs::File,
    io::{BufReader, Read, Seek, SeekFrom},
    path::Path,
};
type Result<T> = std::result::Result<T, String>;
const W: usize = 1600;
const H: usize = 900;

// Convert package resources once, retaining shader text, masks, mesh tracks and
// particle definitions. Never interpret package names as filesystem paths.
#[test]
#[ignore = "prepares the private live collection"]
fn prepare_live() {
    use std::fs;
    let root = Path::new("Caerascape-Native/Collection");
    for item in fs::read_dir(root).unwrap().flatten() {
        let dir = item.path();
        let pkg = dir.join("scene.pkg");
        if !pkg.is_file() || dir.join("resources.json").exists() {
            continue;
        }
        let mut archive = Package::open(&pkg).unwrap();
        let mut manifest = serde_json::Map::new();
        let mut entries: Vec<_> = archive.entries.keys().cloned().collect();
        entries.sort();
        for (i, key) in entries.iter().enumerate() {
            let name = key.as_str();
            let bytes = archive.get(name).unwrap().unwrap();
            let b = bytes.as_slice();
            let asset = if name.ends_with(".json") {
                match serde_json::from_slice::<Value>(b) {
                    Ok(v) => v,
                    Err(_) => {
                        println!("invalid JSON {name}");
                        continue;
                    }
                }
            } else if name.ends_with(".vert") || name.ends_with(".frag") || name.ends_with(".js") {
                Value::String(String::from_utf8_lossy(b).to_string())
            } else if name.starts_with("materials/action_") && name.ends_with(".tex") {
                let key = format!("action{i}.tex");
                fs::write(dir.join(&key), b).unwrap();
                Value::String(key)
            } else if name.ends_with(".tex")
                && b.get(46..54) == Some(b"TEXB0001")
                && word(b, 18) == Ok(0)
            {
                let key = format!("map{i}.rgba");
                let (w, h) = (word(b, 63).unwrap(), word(b, 67).unwrap());
                assert!(w <= 8192 && h <= 8192 && word(b, 71) == Ok(w * h * 4));
                fs::write(dir.join(&key), &b[75..75 + w * h * 4]).unwrap();
                serde_json::json!({"raw":key,"w":w,"h":h})
            } else if name.ends_with(".tex") {
                let image = match texture(b) {
                    Ok(im) => im,
                    Err(e) => {
                        println!("skipping {name}: {e}");
                        continue;
                    }
                };
                let key = format!("asset{i}.png");
                let (w, h) = image.dimensions();
                let image = if w.max(h) > 4096 {
                    let s = 4096.0 / w.max(h) as f32;
                    image::imageops::resize(
                        &image,
                        (w as f32 * s) as u32,
                        (h as f32 * s) as u32,
                        image::imageops::FilterType::Triangle,
                    )
                } else {
                    image
                };
                image.save(dir.join(&key)).unwrap();
                if let Some(blocks) = original_blocks(b, image.dimensions()) {
                    save_blocks(&dir.join(&key), &blocks).unwrap();
                }
                serde_json::json!({"url":key,"w":w,"h":h})
            } else if name.ends_with(".ttf")
                || name.ends_with(".otf")
                || name.ends_with(".mdl")
                || name.ends_with(".mp3")
                || name.ends_with(".ogg")
            {
                let key = format!("asset{i}.{}", name.rsplit('.').next().unwrap());
                fs::write(dir.join(&key), b).unwrap();
                Value::String(key)
            } else {
                continue;
            };
            manifest.insert(name.into(), asset);
        }
        fs::write(
            dir.join("resources.json"),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        fs::write(dir.join("live.caerascape"), b"1").unwrap();
        println!("{}: {} resources", dir.display(), manifest.len());
    }
}
fn word(data: &[u8], i: usize) -> Result<usize> {
    let b = data.get(i..i + 4).ok_or("Incomplete package")?;
    Ok(u32::from_le_bytes(b.try_into().unwrap()) as usize)
}
// PKG offsets are relative to the end of the directory. Keep only that
// directory in memory and seek directly to the assets needed for each layer.
pub(crate) struct Package {
    file: BufReader<File>,
    entries: HashMap<String, (u64, usize)>,
}

impl Package {
    pub(crate) fn open(path: &Path) -> Result<Self> {
        let mut file = BufReader::new(File::open(path).map_err(|e| e.to_string())?);
        let len = file.get_ref().metadata().map_err(|e| e.to_string())?.len();
        let mut header = [0; 16];
        file.read_exact(&mut header)
            .map_err(|_| "Incomplete package")?;
        if &header[4..8] != b"PKGV" {
            return Err("Expected a scene PKG".into());
        }
        let count = word(&header, 12)?;
        if count > 20000 {
            return Err("Too many package entries".into());
        }
        let mut entries = HashMap::with_capacity(count);
        let mut name_bytes = 0usize;
        for _ in 0..count {
            let mut size = [0; 4];
            file.read_exact(&mut size)
                .map_err(|_| "Incomplete package")?;
            let n = u32::from_le_bytes(size) as usize;
            if n > 4096 || name_bytes + n > 16 * 1024 * 1024 {
                return Err("Package directory too large".into());
            }
            name_bytes += n;
            let mut name = vec![0; n];
            let mut span = [0; 8];
            file.read_exact(&mut name)
                .and_then(|_| file.read_exact(&mut span))
                .map_err(|_| "Incomplete entry")?;
            let name = String::from_utf8(name).map_err(|e| e.to_string())?;
            entries.insert(name, (word(&span, 0)? as u64, word(&span, 4)?));
        }
        let start = file.stream_position().map_err(|e| e.to_string())?;
        for (offset, size) in entries.values_mut() {
            *offset += start;
            if *offset + *size as u64 > len {
                return Err("Invalid asset range".into());
            }
        }
        Ok(Self { file, entries })
    }

    pub(crate) fn has_coast(&self) -> bool {
        self.entries
            .contains_key("shaders/effects/shiokaze_ultra.frag")
            && self.entries.contains_key("materials/shiokaze_wind.tex")
    }

    // Stream raw RGBA atlases into GL without expanding the entire package.
    pub(crate) fn raw_rgba(&mut self, name: &str) -> Result<(i32, i32, impl Read + '_)> {
        let &(offset, size) = self
            .entries
            .get(name)
            .ok_or_else(|| format!("Missing {name}"))?;
        let mut header = [0u8; 75];
        if size < header.len() {
            return Err(format!("Truncated {name}"));
        }
        self.file
            .seek(SeekFrom::Start(offset))
            .and_then(|_| self.file.read_exact(&mut header))
            .map_err(|e| e.to_string())?;
        let w = word(&header, 63)?;
        let h = word(&header, 67)?;
        if &header[..4] != b"TEXV"
            || &header[46..54] != b"TEXB0001"
            || word(&header, 18)? != 0
            || !(1..=8192).contains(&w)
            || !(1..=8192).contains(&h)
            || word(&header, 71)? != w * h * 4
            || size < 75 + w * h * 4
        {
            return Err(format!("Invalid RGBA atlas {name}"));
        }
        Ok((
            w as i32,
            h as i32,
            (&mut self.file).take((w * h * 4) as u64),
        ))
    }

    pub(crate) fn get(&mut self, name: &str) -> Result<Option<Vec<u8>>> {
        let Some(&(offset, size)) = self.entries.get(name) else {
            return Ok(None);
        };
        if size > 256_000_000 {
            return Err(format!("Asset exceeds 256 MB: {name}"));
        }
        let mut bytes = vec![0; size];
        self.file
            .seek(SeekFrom::Start(offset))
            .and_then(|_| self.file.read_exact(&mut bytes))
            .map_err(|e| format!("{name}: {e}"))?;
        Ok(Some(bytes))
    }
}
pub(crate) fn texture(b: &[u8]) -> Result<RgbaImage> {
    if b.get(..4) != Some(b"TEXV") {
        return Err("Invalid TEX".into());
    }
    let kind = word(b, 18)?;
    let (width, height) = (word(b, 34)?, word(b, 38)?);
    let i = match b.get(46..54) {
        Some(b"TEXB0001" | b"TEXB0002") => 63,
        Some(b"TEXB0003") => 67,
        Some(b"TEXB0004") => 71,
        _ => return Err("Unsupported TEX version".into()),
    };
    let (w, h) = (word(b, i)?, word(b, i + 4)?);
    if w == 0 || h == 0 || w > 10000 || h > 10000 || w * h > 45000000 {
        return Err("Invalid texture dimensions".into());
    }
    let plain = b.get(46..54) == Some(b"TEXB0001");
    let offset = if plain { 12 } else { 20 };
    let n = word(b, i + offset - 4)?;
    let raw = b
        .get(i + offset..i + offset + n)
        .ok_or("Missing texture data")?;
    let bytes;
    let raw = if !plain && word(b, i + 8)? == 1 {
        let size = word(b, i + 12)?;
        if size > 180000000 {
            return Err("Texture too large".into());
        }
        bytes = lz4_flex::block::decompress(raw, size).map_err(|e| e.to_string())?;
        &bytes[..]
    } else {
        raw
    };
    if raw.starts_with(b"\x89PNG") || raw.starts_with(&[255, 216]) {
        let mut reader = image::ImageReader::new(std::io::Cursor::new(raw))
            .with_guessed_format()
            .map_err(|e| e.to_string())?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(10000);
        limits.max_image_height = Some(10000);
        limits.max_alloc = Some(320000000);
        reader.limits(limits);
        return reader
            .decode()
            .map(|v| v.into_rgba8())
            .map_err(|e| e.to_string());
    }
    let mut img = RgbaImage::new(w as _, h as _);
    match kind {
        4..=6 => {
            let mut pix = vec![0; w * h];
            let decode = match kind {
                4 => texture2ddecoder::decode_bc3,
                5 => texture2ddecoder::decode_bc2,
                _ => texture2ddecoder::decode_bc3,
            };
            decode(raw, w, h, &mut pix).map_err(str::to_owned)?;
            for (color, p) in img.pixels_mut().zip(pix) {
                let [b, g, r, a] = p.to_le_bytes();
                *color = Rgba([r, g, b, a]);
            }
        }
        0 | 8 | 9 => {
            let channels = match kind {
                0 => 4,
                8 => 2,
                _ => 1,
            };
            if raw.len() < w * h * channels {
                return Err("Incomplete mask".into());
            }
            for (p, v) in img.pixels_mut().zip(raw.chunks_exact(channels)) {
                *p = Rgba([
                    v[0],
                    *v.get(1).unwrap_or(&v[0]),
                    *v.get(2).unwrap_or(&v[0]),
                    *v.get(3).unwrap_or(&255),
                ]);
            }
        }
        _ => return Err(format!("Unsupported texture format {kind}")),
    }
    if width > 0 && height > 0 && width <= w && height <= h && (width != w || height != h) {
        return Ok(image::imageops::crop_imm(&img, 0, 0, width as _, height as _).to_image());
    }
    Ok(img)
}
fn value(v: &Value) -> &Value {
    v.get("value").unwrap_or(v)
}
fn vec3(v: &Value, default: f32) -> [f32; 3] {
    let mut a = [default; 3];
    for (x, t) in a
        .iter_mut()
        .zip(value(v).as_str().unwrap_or("").split_whitespace())
    {
        *x = t.parse().unwrap_or(default);
    }
    a
}
#[derive(Clone, Copy)]
struct Transform {
    x: f32,
    y: f32,
    sx: f32,
    sy: f32,
    angle: f32,
}
fn transform(objects: &[Value], o: &Value, depth: u8) -> Transform {
    let [x, y, _] = vec3(&o["origin"], 0.);
    let [sx, sy, _] = vec3(&o["scale"], 1.);
    let angle = vec3(&o["angles"], 0.)[2];
    if depth < 10
        && o["parent"].is_number()
        && let Some(p) = objects.iter().find(|p| p["id"] == o["parent"])
    {
        let t = transform(objects, p, depth + 1);
        let (s, c) = t.angle.sin_cos();
        return Transform {
            x: t.x + x * t.sx * c - y * t.sy * s,
            y: t.y + y * t.sy * c + x * t.sx * s,
            sx: sx * t.sx,
            sy: sy * t.sy,
            angle: angle + t.angle,
        };
    }
    Transform {
        x,
        y,
        sx,
        sy,
        angle,
    }
}
#[derive(Clone, Copy, Default)]
struct Motion {
    dx: f32,
    dy: f32,
    glow: f32,
    phase: f32,
}
// MDLV0023 uses indexed triangles with interleaved positions, skinning data and UVs.
fn puppet(data: &[u8], src: &RgbaImage, t: Transform) -> Result<RgbaImage> {
    let header = data.get(21..).ok_or("Missing mesh")?;
    let end = header
        .iter()
        .position(|&b| b == 0)
        .ok_or("Missing material")?
        + 22;
    let start = end + 32;
    let len = word(data, start)?;
    if len % 80 != 0 || len > 80 * 65536 {
        return Err("Unsupported vertex layout".into());
    }
    let vertex = data
        .get(start + 4..start + 4 + len)
        .ok_or("Truncated vertices")?;
    let i = start + 4 + len;
    let indices = data
        .get(i + 4..i + 4 + word(data, i)?)
        .ok_or("Truncated triangles")?;
    let (sn, cs) = t.angle.sin_cos();
    let mut points = vec![];
    for v in vertex.chunks_exact(80) {
        let read = |i: usize| f32::from_le_bytes(v[i..i + 4].try_into().unwrap());
        let (x, y) = (read(0) * t.sx, read(4) * t.sy);
        points.push([
            (t.x + cs * x - sn * y) * W as f32 / 3840.,
            (2160. - t.y - sn * x - cs * y) * H as f32 / 2160.,
            read(72),
            read(76),
        ]);
    }
    let mut layer = blank();
    let mut budget = W * H * 60;
    for tri in indices.chunks_exact(6) {
        let get = |n: usize| {
            points
                .get(u16::from_le_bytes([tri[n], tri[n + 1]]) as usize)
                .ok_or("Bad mesh index")
        };
        let (a, b, c) = (get(0)?, get(2)?, get(4)?);
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let ex = c[0] - a[0];
        let ey = c[1] - a[1];
        let det = dx * ey - dy * ex;
        if det.abs() < 0.00001 {
            continue;
        }
        let bounds = |j: usize, max: usize| {
            (a[j].min(b[j]).min(c[j]) as usize).min(max)
                ..(a[j].max(b[j]).max(c[j]).ceil() as usize).min(max)
        };
        let xx = bounds(0, W);
        let yy = bounds(1, H);
        budget = budget
            .checked_sub(xx.len() * yy.len())
            .ok_or("Mesh too complex")?;
        for y in yy {
            for x in xx.clone() {
                let (px, py) = (x as f32 + 0.5 - a[0], y as f32 + 0.5 - a[1]);
                let u = (px * ey - py * ex) / det;
                let v = (py * dx - px * dy) / det;
                if u < -0.0001 || v < -0.0001 || u + v > 1.0001 {
                    continue;
                }
                let uv = |j: usize, n: u32| {
                    ((a[j] * (1. - u - v) + b[j] * u + c[j] * v) * n as f32)
                        .clamp(0., (n - 1) as f32) as u32
                };
                let p = src.get_pixel(uv(2, src.width()), uv(3, src.height()));
                if p[3] == 0 {
                    continue;
                }
                let dst = layer.get_pixel_mut(x as _, y as _);
                let alpha = p[3] as f32 / 255.;
                let rem = dst[3] as f32 / 255. * (1. - alpha);
                for j in 0..3 {
                    dst[j] = ((p[j] as f32 * alpha + dst[j] as f32 * rem) / (alpha + rem)) as u8;
                }
                dst[3] = ((alpha + rem) * 255.) as u8;
            }
        }
    }
    Ok(layer)
}
pub struct Scene {
    base: RgbaImage,
    flow: Vec<Motion>,
    weather: u8,
}
impl Scene {
    pub fn load(path: &Path) -> Result<Self> {
        let mut files = Package::open(path)?;
        let scene: Value =
            serde_json::from_slice(&files.get("scene.json")?.ok_or("No scene.json")?)
                .map_err(|e| e.to_string())?;
        let objects = scene["objects"].as_array().ok_or("Missing scene objects")?;
        let mut base = RgbaImage::from_pixel(W as _, H as _, Rgba([0, 0, 0, 255]));
        let mut flow = vec![Motion::default(); W * H];
        let mut count = 0;
        let mut weather = 0;
        for o in objects {
            if value(&o["visible"]) == false {
                continue;
            }
            // Skip children of one-shot title cards after the intro fades out.
            if o["parent"].is_number()
                && objects.iter().any(|p| {
                    p["id"] == o["parent"]
                        && p["image"] == "models/util/solidlayer.json"
                        && p["alpha"]["animation"]["options"]["mode"] == "single"
                        && p["alpha"]["animation"]["c0"]
                            .as_array()
                            .and_then(|keys| keys.last())
                            .and_then(|key| key["value"].as_f64())
                            == Some(0.)
                })
            {
                continue;
            }
            if let Some(p) = o["particle"].as_str() {
                let p = p.to_lowercase();
                weather = weather.max(if p.contains("rain") {
                    3
                } else if p.contains("ember") || p.contains("fire") {
                    2
                } else {
                    1
                });
            }
            let Some(model) = o["image"]
                .as_str()
                .and_then(|v| v.strip_prefix("models/"))
                .and_then(|v| v.strip_suffix(".json"))
            else {
                continue;
            };
            if model.contains('/') || model.starts_with("AudioIcon") {
                continue;
            }
            let Some(raw) = files.get(&format!("materials/{model}.tex"))? else {
                continue;
            };
            let mut t = transform(objects, o, 0);
            let [mut sw, mut sh, _] = vec3(&o["size"], 0.);
            if sw * t.sx == 0. || sh * t.sy == 0. {
                continue;
            }
            let mut src = texture(&raw).map_err(|e| format!("{model} · {e}"))?;
            drop(raw);
            if let Some(mesh) = files
                .get(&format!("models/{model}_puppet.mdl"))?
                .filter(|m| m.starts_with(b"MDLV0023"))
            {
                src = puppet(&mesh, &src, t)?;
                sw = 3840.;
                sh = 2160.;
                t = Transform {
                    x: 1920.,
                    y: 1080.,
                    angle: 0.,
                    sx: 1.,
                    sy: 1.,
                };
            }
            count += 1;
            let mut effects = vec![];
            if let Some(list) = o["effects"].as_array() {
                for e in list.iter().take(20) {
                    if value(&e["visible"]) == false {
                        continue;
                    }
                    let effect = e["file"].as_str().unwrap_or("");
                    let pass = &e["passes"][0];
                    let mask = pass["textures"]
                        .as_array()
                        .and_then(|l| {
                            l.iter()
                                .filter_map(|v| v.as_str())
                                .find(|s| s.contains("masks/"))
                        })
                        .map(|m| files.get(&format!("materials/{m}.tex")))
                        .transpose()?
                        .flatten()
                        .and_then(|b| texture(&b).ok());
                    let k = if effect.contains("shine")
                        || effect.contains("pulse")
                        || effect.contains("caustics")
                    {
                        2
                    } else if effect.contains("waterflow") || effect.contains("shake") {
                        1
                    } else {
                        0
                    };
                    let strength = value(&pass["constantshadervalues"]["strength"])
                        .as_f64()
                        .unwrap_or(0.2) as f32;
                    effects.push((k, mask, (strength.abs() * 10.).clamp(0.65, 5.)));
                }
            }
            let alpha = value(&o["alpha"]).as_f64().unwrap_or(1.) as f32;
            let (s, c) = t.angle.sin_cos();
            for y in 0..H {
                let yy = 2160. - (y as f32 + 0.5) * 2160. / H as f32 - t.y;
                for x in 0..W {
                    let xx = (x as f32 + 0.5) * 3840. / W as f32 - t.x;
                    let u = 0.5 + (c * xx + s * yy) / (t.sx * sw);
                    let v = 0.5 - (c * yy - s * xx) / (t.sy * sh);
                    if !(0.0..1.).contains(&u) || !(0.0..1.).contains(&v) {
                        continue;
                    }
                    let sample = |img: &RgbaImage| {
                        *img.get_pixel(
                            ((u * img.width() as f32) as u32).min(img.width() - 1),
                            ((v * img.height() as f32) as u32).min(img.height() - 1),
                        )
                    };
                    let p = sample(&src);
                    if p[3] == 0 {
                        continue;
                    }
                    let a = alpha * p[3] as f32 / 255.;
                    let dst = base.get_pixel_mut(x as _, y as _);
                    for k in 0..3 {
                        dst[k] = (dst[k] as f32 * (1. - a) + p[k] as f32 * a) as u8;
                    }
                    let mut m = Motion {
                        phase: u * 6. + v * 4. + count as f32,
                        ..Default::default()
                    };
                    for (kind, mask, strength) in &effects {
                        let q = mask.as_ref().map(sample).unwrap_or(Rgba([64, 64, 64, 255]));
                        let power = q[0] as f32 / 255. * strength;
                        match kind {
                            1 => {
                                m.dx += (q[0] as f32 - 127.) / 127. * strength;
                                m.dy += (q[1] as f32 - 127.) / 127. * strength;
                            }
                            2 => m.glow += power * 0.1,
                            _ => {
                                m.dx += power;
                                m.dy += power * 0.58;
                            }
                        }
                    }
                    if o["animationlayers"].is_array() {
                        m.dy += 1.6;
                        m.dx += 0.9;
                    }
                    let prev = &mut flow[y * W + x];
                    prev.dx = prev.dx * (1. - a) + m.dx * a;
                    prev.dy = prev.dy * (1. - a) + m.dy * a;
                    prev.glow = prev.glow * (1. - a) + m.glow * a;
                    prev.phase = prev.phase * (1. - a) + m.phase * a;
                }
            }
        }
        if count == 0 {
            return Err("No compatible image layers".into());
        }
        Ok(Self {
            base,
            flow,
            weather,
        })
    }
    pub fn frame(&self, t: f32, out: &mut RgbaImage) {
        let waves: [f32; 1024] =
            std::array::from_fn(|i| (t * 1.32 + i as f32 * std::f32::consts::TAU / 1024.).sin());
        for (i, p) in out.pixels_mut().enumerate() {
            let x = i % W;
            let y = i / W;
            let m = self.flow[i];
            let k = (m.phase * 163.) as usize;
            let a = waves[k & 1023];
            let b = waves[(k + 256) & 1023];
            let u = (x as f32 + a * m.dx.clamp(-8., 8.)).clamp(0., (W - 2) as f32);
            let v = (y as f32 + b * m.dy.clamp(-8., 8.)).clamp(0., (H - 2) as f32);
            let (ix, iy) = (u as u32, v as u32);
            let (fx, fy) = (u - ix as f32, v - iy as f32);
            let q = self.base.get_pixel(ix, iy);
            let r = self.base.get_pixel(ix + 1, iy);
            let s = self.base.get_pixel(ix, iy + 1);
            let z = self.base.get_pixel(ix + 1, iy + 1);
            let gain = 1. + a * m.glow.min(0.26);
            for j in 0..3 {
                p[2 - j] = (((q[j] as f32 * (1. - fx) + r[j] as f32 * fx) * (1. - fy)
                    + (s[j] as f32 * (1. - fx) + z[j] as f32 * fx) * fy)
                    * gain) as u8;
            }
            p[3] = 255;
        }
        if self.weather > 0 {
            let rain = self.weather == 3;
            for n in 0..if rain { 550 } else { 100 } {
                let hash = |v: u32| {
                    let x = v.wrapping_mul(0x9e3779b1);
                    (x ^ (x >> 16)).wrapping_mul(0x85ebca6b) as f32 / u32::MAX as f32
                };
                let speed = 0.4 + hash(n + 625);
                let y = (hash(n + 2900) * H as f32 + t * speed * if rain { 620. } else { -30. })
                    .rem_euclid(H as f32);
                let x = (hash(n + 700) * W as f32
                    + if rain {
                        -y * 0.22
                    } else {
                        (t * speed + n as f32).sin() * 29.
                    })
                .rem_euclid(W as f32);
                for j in 0..if rain { 14 } else { 3 } {
                    let px =
                        out.get_pixel_mut((x as u32 + j / 5) % W as u32, (y as u32 + j) % H as u32);
                    let strength = if rain { 24 } else { (speed * 68.) as u8 };
                    for c in 0..3 {
                        px[c] = px[c].saturating_add(if self.weather == 2 && c < 2 {
                            strength / 3
                        } else {
                            strength
                        });
                    }
                }
            }
        }
    }
}
pub fn blank() -> RgbaImage {
    RgbaImage::new(W as _, H as _)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn invalid() {
        let path = std::env::temp_dir().join(format!("caera-invalid-{}.pkg", std::process::id()));
        std::fs::write(&path, b"PKG").unwrap();
        assert!(Package::open(&path).is_err());
        std::fs::remove_file(path).unwrap();
        assert!(texture(b"bad").is_err());
    }
    #[test]
    fn sparse_package_reads_only_requested_assets() {
        use std::io::Write;
        let path = std::env::temp_dir().join(format!("caera-sparse-{}.pkg", std::process::id()));
        let mut file = File::create(&path).unwrap();
        file.write_all(b"\x08\0\0\0PKGV0025\x02\0\0\0").unwrap();
        for (name, offset, len) in [
            ("unused", 0u32, 300_000_000u32),
            ("scene.json", 300_000_000, 2),
        ] {
            file.write_all(&(name.len() as u32).to_le_bytes()).unwrap();
            file.write_all(name.as_bytes()).unwrap();
            file.write_all(&offset.to_le_bytes()).unwrap();
            file.write_all(&len.to_le_bytes()).unwrap();
        }
        file.seek(SeekFrom::Current(300_000_000)).unwrap();
        file.write_all(b"{}").unwrap();
        let mut package = Package::open(&path).unwrap();
        assert_eq!(package.get("scene.json").unwrap().unwrap(), b"{}");
        assert!(package.get("unused").is_err());
        assert!(package.get("missing").unwrap().is_none());
        drop(package);
        file.set_len(file.metadata().unwrap().len() - 1).unwrap();
        drop(file);
        assert!(Package::open(&path).is_err());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    #[ignore = "set CAERASCAPE_TEST_PKG to a local scene package"]
    fn render_local_package() {
        let path = std::env::var_os("CAERASCAPE_TEST_PKG").unwrap();
        let scene = Scene::load(Path::new(&path)).unwrap();
        let mut first = blank();
        let mut second = blank();
        scene.frame(0., &mut first);
        scene.frame(1., &mut second);
        let colored = first
            .pixels()
            .filter(|p| p[0] != 0 || p[1] != 0 || p[2] != 0)
            .count();
        let changed = first
            .pixels()
            .zip(second.pixels())
            .filter(|(a, b)| a != b)
            .count();
        println!("{colored} nonblack pixels, {changed} changed after one second");
        assert!(colored > 0);
        if let Some(path) = std::env::var_os("CAERASCAPE_TEST_FRAME_OUTPUT") {
            use std::io::Write;
            let mut file = File::create_new(path).unwrap();
            file.write_all(first.as_raw()).unwrap();
            file.write_all(second.as_raw()).unwrap();
        }
    }

    #[test]
    #[ignore = "private local collection"]
    fn scenes() {
        let mut count = 0;
        for entry in std::fs::read_dir(crate::folders::fixtures().join("Collection")).unwrap() {
            let dir = entry.unwrap().path();
            let p = dir.join("scene.pkg");
            if !p.exists() {
                continue;
            }
            let scene = Scene::load(&p).unwrap();
            let mut out = blank();
            scene.frame(0., &mut out);
            let first = out.clone();
            scene.frame(1., &mut out);
            let changed = first
                .pixels()
                .zip(out.pixels())
                .filter(|(a, b)| a != b)
                .count();
            println!("{} changed {changed}", dir.display());
            for px in out.pixels_mut() {
                px.0.swap(0, 2);
            }
            image::imageops::thumbnail(&out, 480, 270)
                .save(format!(
                    "target/{}.png",
                    dir.file_name().unwrap().to_string_lossy()
                ))
                .unwrap();
            assert!(changed > 1000);
            count += 1;
        }
        assert_eq!(count, 7);
    }
}

// Hash the encoded source in bounded reads so any edit invalidates its companion.
// DefaultHasher changes across Rust versions are harmless cache misses.
pub(crate) fn texture_hash(file: &Path) -> std::io::Result<u64> {
    use std::hash::Hasher;
    let mut file = File::open(file)?;
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    let mut chunk = [0u8; 32768];
    loop {
        let n = file.read(&mut chunk)?;
        if n == 0 {
            return Ok(hash.finish());
        }
        hash.write(&chunk[..n]);
    }
}
pub(crate) fn block_hash(source: u64, w: u32, h: u32, data: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    (source, w, h, data).hash(&mut hash);
    hash.finish()
}
// Only unpadded single-frame TEXB0002 BC3 assets qualify. No recompression.
#[cfg(test)]
fn original_blocks(b: &[u8], (w, h): (u32, u32)) -> Option<Vec<u8>> {
    let n = w as usize * h as usize;
    if b.get(46..54)? != b"TEXB0002"
        || word(b, 18).ok()? != 4
        || word(b, 55).ok()? != 1
        || word(b, 59).ok()? != 1
        || w % 4 != 0
        || h % 4 != 0
        || n < 262144
        || n > 4096 * 4096
        || word(b, 63).ok()? != w as usize
        || word(b, 67).ok()? != h as usize
        || word(b, 71).ok()? != 1
        || word(b, 75).ok()? != n
    {
        return None;
    }
    let data = lz4_flex::block::decompress(b.get(83..83 + word(b, 79).ok()?)?, n).ok()?;
    (data.len() == n).then_some(data)
}
#[cfg(test)]
fn save_blocks(path: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let (w, h) = image::image_dimensions(path).map_err(std::io::Error::other)?;
    let hash = block_hash(texture_hash(path)?, w, h, data);
    let mut file = File::create(path.with_extension("bc3"))?;
    file.write_all(&hash.to_le_bytes())?;
    file.write_all(data)
}
#[test]
#[ignore = "optional original local package for an existing prepared collection"]
fn verify_original_blocks() -> Result<()> {
    let Ok(pkg) = std::env::var("CAERASCAPE_BC3_PACKAGE") else {
        return Ok(());
    };
    let path = Path::new(&pkg);
    let id = path
        .parent()
        .and_then(Path::file_name)
        .ok_or("Project ID required")?;
    let dir = Path::new("Caerascape-Native/Collection").join(id);
    let d: Value =
        serde_json::from_reader(File::open(dir.join("resources.json")).unwrap()).unwrap();
    let mut package = Package::open(path)?;
    let mut count = 0;
    for (name, entry) in d.as_object().unwrap() {
        let Some(file) = entry["url"].as_str() else {
            continue;
        };
        if !name.ends_with(".tex")
            || !file.starts_with("asset")
            || !file.ends_with(".png")
            || file.contains(['/', '\\', ':'])
        {
            continue;
        }
        let path = dir.join(file);
        let size = image::image_dimensions(&path).map_err(|e| e.to_string())?;
        if size.0 as u64 * (size.1 as u64) < 262144 {
            continue;
        }
        let Some(b) = package.get(name)? else {
            continue;
        };
        let Some(blocks) = original_blocks(&b, size) else {
            continue;
        };
        if image::open(&path).unwrap().into_rgba8() != texture(&b)? {
            continue;
        }
        if std::env::var_os("CAERASCAPE_WRITE_BC3").is_some()
            && !path.with_extension("bc3").exists()
        {
            save_blocks(&path, &blocks).map_err(|e| e.to_string())?;
        }
        println!("Verified {name} {size:?}");
        count += 1;
    }
    assert!(count > 0);
    println!("Matched {count} original textures");
    Ok(())
}

pub(crate) fn checked_blocks(path: &Path, w: u32, h: u32) -> Option<Vec<u8>> {
    if w == 0 || h == 0 || w % 4 != 0 || h % 4 != 0 || w.max(h) > 4096 {
        return None;
    }
    let mut file = std::fs::File::open(path.with_extension("bc3")).ok()?;
    let size = (w * h) as usize;
    if file.metadata().ok()?.len() != size as u64 + 8 {
        return None;
    }
    let mut check = [0; 8];
    file.read_exact(&mut check).ok()?;
    let mut blocks = vec![0; size];
    file.read_exact(&mut blocks).ok()?;
    if block_hash(texture_hash(path).ok()?, w, h, &blocks) != u64::from_le_bytes(check) {
        return None;
    }
    Some(blocks)
}
