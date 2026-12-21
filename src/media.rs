use eframe::egui::*;
use image::{AnimationDecoder, RgbaImage};
use std::{
    fs::File,
    io::BufReader,
    path::{Path, PathBuf},
    time::Instant,
};

macro_rules! scenes{
 ($($name:literal => $id:literal),*)=>{pub const SCENES:&[(&str,&[u8])]=&[$(($name,include_bytes!(concat!(env!("OUT_DIR"),"/",$id,".gif")))),*];}
}
scenes!("Apricot dusk"=>"0","Quiet tide"=>"1","Solar radio"=>"2","Blue hour"=>"3","Morning mist"=>"4","Velvet horizon"=>"5");
pub const TYPES: &[&str] = &[
    "jpg", "jpeg", "png", "bmp", "webp", "gif", "apng", "tif", "tiff", "tga", "ico", "pnm", "ppm",
    "pgm", "pbm", "hdr", "dds", "mp4", "mkv", "webm", "mov", "m4v", "avi", "wmv", "asf", "mpg",
    "mpeg", "m2ts", "mts", "ts", "3gp", "3g2", "pkg",
];
pub fn ext(p: &Path) -> String {
    p.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
}
pub fn video(p: &Path) -> bool {
    matches!(
        ext(p).as_str(),
        "mp4"
            | "mkv"
            | "webm"
            | "mov"
            | "m4v"
            | "avi"
            | "wmv"
            | "asf"
            | "mpg"
            | "mpeg"
            | "m2ts"
            | "mts"
            | "ts"
            | "3gp"
            | "3g2"
    )
}
pub fn name(p: &Path) -> String {
    p.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
pub fn data_dir() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    std::env::var_os(if cfg!(windows) {
        "LOCALAPPDATA"
    } else {
        "XDG_DATA_HOME"
    })
    .map(PathBuf::from)
    .or_else(|| home.map(|h| h.join(".local/share")))
    .unwrap_or_else(std::env::temp_dir)
    .join("Caerascape")
}
pub fn install(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let root = dir.join("scenes-v1");
    std::fs::create_dir_all(&root)?;
    SCENES
        .iter()
        .map(|(name, bytes)| {
            let p = root.join(format!("{name}.gif"));
            if std::fs::metadata(&p).map(|m| m.len()).ok() != Some(bytes.len() as u64) {
                std::fs::write(&p, bytes)?;
            }
            Ok(p)
        })
        .collect()
}
pub fn thumb(ctx: &Context, path: &Path) -> Option<TextureHandle> {
    let cover = if live(path) {
        ["cover.png", "preview.jpg", "preview.gif", "preview.png"]
            .iter()
            .map(|n| path.with_file_name(n))
            .find(|p| p.is_file())?
    } else {
        path.to_owned()
    };
    let img = image::open(cover).ok()?.thumbnail(440, 248).into_rgba8();
    Some(ctx.load_texture(
        "cover",
        ColorImage::from_rgba_unmultiplied([img.width() as _, img.height() as _], &img),
        TextureOptions::LINEAR,
    ))
}
pub fn live(p: &Path) -> bool {
    ext(p) == "pkg" || crate::bridge::is_project(p)
}
pub enum Live {
    Scene(crate::scene::Scene),
}
impl Live {
    pub fn load(p: &Path) -> Result<Self, String> {
        if ext(p) == "pkg" {
            return crate::scene::Scene::load(p).map(Self::Scene);
        }
        Err("Unsupported input".into())
    }
    pub fn render(&self, seconds: f32, out: &mut RgbaImage) -> Result<(), String> {
        match self {
            Self::Scene(scene) => scene.frame(seconds, out),
        }
        Ok(())
    }
}
pub struct Clip {
    pub live: Option<Live>,
    frames: Vec<(u64, RgbaImage)>,
    total: u64,
    pub start: Instant,
}
impl Clip {
    #[cfg(windows)]
    pub fn placeholder() -> Self {
        Self {
            frames: vec![],
            live: None,
            total: 0,
            start: Instant::now(),
        }
    }
    pub fn read(p: &Path) -> Result<Self, String> {
        let mut clip = Self {
            frames: vec![],
            live: None,
            total: 0,
            start: Instant::now(),
        };
        // The coastal package has its own GPU renderer. Keep only its cover
        // for browsing. The software scene is needed only with effects off.
        if ext(p) == "pkg"
            && crate::scene::Package::open(p).is_ok_and(|pkg| pkg.has_coast())
            && let Ok(cover) = image::open(p.with_file_name("preview.jpg"))
        {
            let mut img = cover.thumbnail(720, 420).into_rgba8();
            for px in img.pixels_mut() {
                px.0.swap(0, 2);
            }
            clip.frames.push((1000, img));
            clip.total = 1000;
            return Ok(clip);
        }
        if crate::bridge::is_project(p) {
            let mut img = image::open(p.with_file_name("cover.png"))
                .or_else(|_| image::open(p.with_file_name("preview.jpg")))
                .map_err(|e| e.to_string())?
                .into_rgba8();
            for px in img.pixels_mut() {
                px.0.swap(0, 2);
            }
            clip.frames.push((1000, img));
            clip.total = 1000;
            return Ok(clip);
        }
        if live(p) {
            let source = Live::load(p)?;
            let mut img = crate::scene::blank();
            source.render(0., &mut img)?;
            clip.frames.push((1000, img));
            clip.total = 1000;
            clip.live = Some(source);
            return Ok(clip);
        }
        if video(p) {
            if !p.is_file() {
                return Err("Video file missing".into());
            }
            return Ok(clip);
        }
        let mut bytes = 0;
        let mut push = |mut img: RgbaImage, ms: u64| -> Result<(), String> {
            bytes += img.len();
            if bytes > 384 * 1024 * 1024 {
                return Err("Animation exceeds 384 MiB decoded. Import as video instead.".into());
            }
            for px in img.pixels_mut() {
                px.0.swap(0, 2);
            }
            clip.total += ms.max(16);
            clip.frames.push((clip.total, img));
            Ok(())
        };
        let reader = || File::open(p).map(BufReader::new).map_err(|e| e.to_string());
        let mut frames = |iter: image::Frames<'_>| -> Result<(), String> {
            for frame in iter {
                let f = frame.map_err(|e| e.to_string())?;
                let (n, d) = f.delay().numer_denom_ms();
                push(f.into_buffer(), (n / d.max(1)) as u64)?;
            }
            Ok(())
        };
        match ext(p).as_str() {
            "gif" => frames(
                image::codecs::gif::GifDecoder::new(reader()?)
                    .map_err(|e| e.to_string())?
                    .into_frames(),
            )?,
            "webp" => {
                let decoder =
                    image::codecs::webp::WebPDecoder::new(reader()?).map_err(|e| e.to_string())?;
                if decoder.has_animation() {
                    frames(decoder.into_frames())?
                } else {
                    push(
                        image::DynamicImage::from_decoder(decoder)
                            .map_err(|e| e.to_string())?
                            .into_rgba8(),
                        1000,
                    )?
                }
            }
            "png" | "apng" => {
                let decoder =
                    image::codecs::png::PngDecoder::new(reader()?).map_err(|e| e.to_string())?;
                if decoder.is_apng().map_err(|e| e.to_string())? {
                    frames(decoder.apng().map_err(|e| e.to_string())?.into_frames())?
                } else {
                    push(
                        image::DynamicImage::from_decoder(decoder)
                            .map_err(|e| e.to_string())?
                            .into_rgba8(),
                        1000,
                    )?
                }
            }
            _ => push(
                image::open(p).map_err(|e| e.to_string())?.into_rgba8(),
                1000,
            )?,
        }
        if clip.frames.is_empty() {
            return Err("Empty animation".into());
        }
        clip.start = Instant::now();
        Ok(clip)
    }
    pub fn index(&self, speed: f32) -> usize {
        self.index_at(self.start.elapsed(), speed)
    }
    pub fn index_at(&self, elapsed: std::time::Duration, speed: f32) -> usize {
        let t = (elapsed.as_secs_f64() * 1000. * speed as f64) as u64 % self.total.max(1);
        self.frames.partition_point(|f| f.0 <= t)
    }
    pub fn get(&self, i: usize) -> Option<&RgbaImage> {
        self.frames.get(i).map(|f| &f.1)
    }
    pub fn animated(&self) -> bool {
        self.frames.len() > 1
    }
    pub fn preview(&self, idx: usize) -> Option<ColorImage> {
        let img = self.get(idx)?;
        let scale = (720. / img.width() as f32).min(420. / img.height() as f32);
        let mut small = if scale < 1. {
            image::imageops::thumbnail(
                img,
                ((img.width() as f32 * scale) as u32).max(1),
                ((img.height() as f32 * scale) as u32).max(1),
            )
        } else {
            img.clone()
        };
        for px in small.pixels_mut() {
            px.0.swap(0, 2);
        }
        Some(ColorImage::from_rgba_unmultiplied(
            [small.width() as _, small.height() as _],
            &small,
        ))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bundled_loops() {
        for (_, data) in SCENES {
            let gif = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(data)).unwrap();
            let frames = gif.into_frames().collect_frames().unwrap();
            assert_eq!(frames.len(), 48);
            assert_eq!(frames[0].buffer().dimensions(), (640, 360));
            assert_ne!(frames[0].buffer(), frames[24].buffer());
        }
    }
    #[test]
    fn media_types() {
        for e in [
            "MP4", "wmv", "avi", "m4v", "3gp", "mkv", "webm", "ts", "mov",
        ] {
            assert!(video(Path::new(&format!("clip.{e}"))));
        }
        assert!(!video(Path::new("test.mp4.png")));
    }
}
