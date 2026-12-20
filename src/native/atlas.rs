//! Shared TEX dependencies of prepared private Workshop projects.
//! Files are read only from the portable folder. Never look up a Steam installation at playback.
use super::*;
#[derive(Clone, Copy, Default)]
pub struct Atlas {
    pub cols: u16,
    pub rows: u16,
}
impl Atlas {
    fn read(raw: &[u8], w: u32, h: u32) -> Self {
        // Only accept the uniform row-major grids used by the particle presets.
        let Some(i) = raw
            .windows(8)
            .rposition(|b| b == b"TEXS0002" || b == b"TEXS0003")
        else {
            return Self::default();
        };
        let start = if raw[i + 7] == b'3' { 21 } else { 13 };
        let b = &raw[i..];
        let word = |pos| {
            b.get(pos..pos + 4)
                .map(|s| u32::from_le_bytes(s.try_into().unwrap()))
                .unwrap_or(0)
        };
        let n = word(9);
        if !(2..=1024).contains(&n) || b.len() != start + n as usize * 32 {
            return Self::default();
        }
        let fw = f32::from_bits(word(start + 16)) as u32;
        let fh = f32::from_bits(word(start + 28)) as u32;
        if fw == 0 || fh == 0 || w % fw != 0 || h % fh != 0 || (w / fw) * (h / fh) != n {
            return Self::default();
        }
        Self {
            cols: (w / fw) as _,
            rows: (h / fh) as _,
        }
    }
    pub fn map(self, v: &mut [Vertex; 4], phase: f32, t: Tex) {
        if self.cols == 0 || self.rows == 0 {
            return;
        }
        let nx = self.cols as f32;
        let ny = self.rows as f32;
        let at = (phase.rem_euclid(1.) * (nx * ny)).floor().min(nx * ny - 1.);
        let ix = at % nx;
        let iy = (at / nx).floor();
        // Clamp to the centers of the outer texels to avoid bleeding across cells.
        for vertex in v {
            vertex[2] = (ix + vertex[2]) / nx + (0.5 - vertex[2]) / t.w as f32;
            vertex[3] = (iy + vertex[3]) / ny + (0.5 - vertex[3]) / t.h as f32;
        }
    }
}
fn file(dir: &Path, name: &str) -> Option<PathBuf> {
    if !name.starts_with("particle/") && !name.starts_with("pattern/") && !name.starts_with("util/")
    {
        return None;
    }
    if !name
        .bytes()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'/' | b'_'))
    {
        return None;
    }
    let root = dir.parent()?.parent()?;
    Some(
        root.join("Shared")
            .join(format!("{}.tex", name.replace('/', "-"))),
    )
}
fn decode(raw: &[u8], particle: bool) -> R<(image::RgbaImage, Atlas)> {
    let pixels = crate::scene::texture(raw)?;
    let atlas = if particle {
        Atlas::read(raw, pixels.width(), pixels.height())
    } else {
        Atlas::default()
    };
    Ok((pixels, atlas))
}
pub fn load(g: &mut Gpu, dir: &Path, name: &str) -> R<Option<Tex>> {
    let Some(path) = file(dir, name) else {
        return Ok(None);
    };
    let raw = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(err(e)),
    };
    let particle = name.starts_with("particle/");
    let (img, atlas) = decode(&raw, particle).map_err(|e| format!("{name}: {e}"))?;
    // Preserve the original channels. The GPU reconstructs RGB and opacity
    // at sampling time, so even animated sheets need only 1 or 2 bytes/texel.
    let mut t = match (particle, raw[18]) {
        (true, fmt @ (8 | 9)) => g.particle_sheet(&img, fmt == 9)?,
        _ => g.image(name, &img, !particle)?,
    };
    t.atlas = atlas;
    g.pool.insert(name.to_owned(), t);
    Ok(Some(t))
}
#[test]
#[ignore = "private portable textures"]
fn shared_sheets() -> R<()> {
    let mut count = 0;
    for entry in std::fs::read_dir("Caerascape-Native/Shared").map_err(err)? {
        let path = entry.map_err(err)?.path();
        if path.extension().is_none_or(|v| v != "tex") {
            continue;
        }
        let n = path.file_stem().unwrap().to_string_lossy();
        let data = std::fs::read(&path).map_err(err)?;
        let (img, grid) =
            decode(&data, n.starts_with("particle-")).map_err(|e| format!("{n}: {e}"))?;
        if matches!(
            &*n,
            "particle-fire-fire1" | "particle-smoke-smoke2" | "particle-bubbles-bubble3"
        ) {
            assert_eq!((grid.cols, grid.rows), (8, 8));
        }
        if n.starts_with("particle-") {
            let opacity = match data[18] {
                9 => 0,
                8 => 1,
                _ => 3,
            };
            let lo = img.pixels().map(|p| p[opacity]).min().unwrap();
            let hi = img.pixels().map(|p| p[opacity]).max().unwrap();
            println!(
                "{n} {}x{} grid {}x{} opacity {lo}..{hi}",
                img.width(),
                img.height(),
                grid.cols,
                grid.rows
            );
        }
        count += 1
    }
    assert!(count >= 25);
    Ok(())
}
