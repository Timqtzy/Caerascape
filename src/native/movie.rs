use super::*;
use mp4::Mp4Reader;
use openh264::{decoder::Decoder, formats::YUVSource};

// Convert two rows at a time, sharing 4:2:0 chroma. The fixed-point
// coefficients and rounding match OpenH264's AVX2 RGBA output byte for byte.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn bgra(y: &impl YUVSource, out: &mut [u8]) {
    use std::arch::x86_64::*;
    let (w, h) = y.dimensions();
    let (sy, su, sv) = y.strides();
    assert!(w % 16 == 0 && h % 2 == 0 && out.len() == w * h * 4);
    for row in (0..h).step_by(2) {
        let u = &y.u()[row / 2 * su..][..w / 2];
        let v = &y.v()[row / 2 * sv..][..w / 2];
        let first = &y.y()[row * sy..][..w];
        let second = &y.y()[(row + 1) * sy..][..w];
        for x in (0..w).step_by(16) {
            // Each load is inside a checked row slice. Stores cover 16 whole
            // BGRA pixels per row and do not require aligned source or output.
            unsafe {
                let chroma = |p: &[u8]| {
                    let c = _mm_loadl_epi64(p.as_ptr().add(x / 2).cast());
                    _mm256_sub_epi16(
                        _mm256_cvtepu8_epi16(_mm_unpacklo_epi8(c, c)),
                        _mm256_set1_epi16(128),
                    )
                };
                let u = chroma(u);
                let v = chroma(v);
                let mul = |a, k| _mm256_mullo_epi16(a, _mm256_set1_epi16(k));
                let bias = _mm256_set1_epi16(32);
                let r = _mm256_add_epi16(
                    bias,
                    _mm256_add_epi16(mul(v, 102), _mm256_srai_epi16::<2>(v)),
                );
                let g = _mm256_add_epi16(bias, _mm256_add_epi16(mul(u, -25), mul(v, -52)));
                let b = _mm256_add_epi16(bias, mul(u, 129));
                for (j, line) in [first, second].into_iter().enumerate() {
                    let yy = _mm256_sub_epi16(
                        _mm256_cvtepu8_epi16(_mm_loadu_si128(line.as_ptr().add(x).cast())),
                        _mm256_set1_epi16(16),
                    );
                    let l = _mm256_add_epi16(mul(yy, 74), _mm256_srai_epi16::<1>(yy));
                    let channel = |k| {
                        let a = _mm256_srai_epi16::<6>(_mm256_adds_epi16(l, k));
                        _mm_packus_epi16(
                            _mm256_castsi256_si128(a),
                            _mm256_extracti128_si256::<1>(a),
                        )
                    };
                    let (b, g, r) = (channel(b), channel(g), channel(r));
                    let alpha = _mm_set1_epi8(-1);
                    let p = out.as_mut_ptr().add(((row + j) * w + x) * 4);
                    for (i, bg, ra) in [
                        (0, _mm_unpacklo_epi8(b, g), _mm_unpacklo_epi8(r, alpha)),
                        (32, _mm_unpackhi_epi8(b, g), _mm_unpackhi_epi8(r, alpha)),
                    ] {
                        _mm_storeu_si128(p.add(i).cast(), _mm_unpacklo_epi16(bg, ra));
                        _mm_storeu_si128(p.add(i + 16).cast(), _mm_unpackhi_epi16(bg, ra));
                    }
                }
            }
        }
    }
}

trait ReadSeek: std::io::Read + std::io::Seek {}
impl<T: std::io::Read + std::io::Seek> ReadSeek for T {}
pub struct Movie {
    #[cfg(windows)]
    hardware: Option<super::mf::Reader>,
    mp4: Mp4Reader<Box<dyn ReadSeek>>,
    decoder: Option<Decoder>,
    packet: Vec<u8>,
    id: u32,
    header: Vec<u8>,
    count: u32,
    fps: f32,
    starts_with_idr: bool,
    next: u32,
    shown: u32,
    cycle: u32,
    tail: std::collections::VecDeque<image::RgbaImage>,
}
impl Movie {
    pub fn open(path: &Path) -> R<Self> {
        let file = std::fs::File::open(path).map_err(err)?;
        let len = file.metadata().map_err(err)?.len();
        let input: Box<dyn ReadSeek> = if crate::preferences::CURRENT.with_borrow(|o| o.cache) {
            Box::new(std::io::Cursor::new(std::fs::read(path).map_err(err)?))
        } else {
            Box::new(std::io::BufReader::new(file))
        };
        let mp4 = Mp4Reader::read_header(input, len).map_err(err)?;
        let (&id, track) = mp4
            .tracks()
            .iter()
            .find(|(_, t)| t.sequence_parameter_set().is_ok())
            .ok_or("Project needs an AVC video")?;
        let mut header = vec![];
        for unit in [
            track.sequence_parameter_set(),
            track.picture_parameter_set(),
        ] {
            header.extend_from_slice(&[0, 0, 0, 1]);
            header.extend_from_slice(unit.map_err(err)?)
        }
        let count = track.sample_count();
        let fps = track.frame_rate() as f32;
        if count == 0 || fps <= 0. {
            return Err("Empty video".into());
        }

        Ok(Self {
            #[cfg(windows)]
            hardware: if crate::preferences::CURRENT.with_borrow(|o| o.win_decoder && !o.cache) {
                super::mf::Reader::open(path).ok()
            } else {
                None
            },
            decoder: None,
            packet: Vec::new(),
            id,
            header,
            count,
            fps,
            mp4,
            starts_with_idr: false,
            next: 1,
            shown: 0,
            cycle: 0,
            tail: Default::default(),
        })
    }
    pub fn frame(&mut self, time: f32, out: &mut image::RgbaImage) -> R<bool> {
        let absolute = (time * self.fps) as u32;
        let cycle = absolute / self.count;
        let wanted = absolute % self.count + 1;
        #[cfg(windows)]
        if let Some(reader) = &mut self.hardware {
            if self.cycle == cycle && self.shown == wanted {
                return Ok(false);
            }
            match reader.frame((wanted as f32 - 0.5) / self.fps, out) {
                Ok(updated) => {
                    self.shown = wanted;
                    self.cycle = cycle;
                    return Ok(updated);
                }
                Err(_) => {
                    self.hardware = None;
                    self.shown = 0;
                }
            }
        }
        if self.cycle != cycle {
            // A closed GOP starting with an IDR resets all reference pictures.
            // Keep the decoder arena only if no delayed pictures are outstanding.
            if !self.starts_with_idr || self.shown + 1 != self.next || !self.tail.is_empty() {
                self.decoder = None;
            }
            self.cycle = cycle;
            self.tail.clear();
            self.shown = 0;
            self.next = 1
        }
        if self.shown >= wanted {
            return Ok(false);
        }
        if self.decoder.is_none() {
            self.decoder = Some(Decoder::new().map_err(err)?);
        }
        let decoder = self.decoder.as_mut().unwrap();
        while self.next <= self.count {
            let sample = self
                .mp4
                .read_sample(self.id, self.next)
                .map_err(err)?
                .ok_or("Missing AVC packet")?;
            let data = &mut self.packet;
            data.clear();
            if self.next == 1 {
                data.extend_from_slice(&self.header);
            }
            let mut b = &sample.bytes[..];
            while b.len() >= 4 {
                let n = u32::from_be_bytes(b[..4].try_into().unwrap()) as usize;
                b = &b[4..];
                if n > b.len() {
                    return Err("Truncated AVC packet".into());
                }
                if self.next == 1 && n > 0 && b[0] & 31 == 5 {
                    self.starts_with_idr = true;
                }
                data.extend_from_slice(&[0, 0, 0, 1]);
                data.extend_from_slice(&b[..n]);
                b = &b[n..];
            }
            self.next += 1;
            if let Some(yuv) = decoder.decode(data).map_err(err)? {
                self.shown += 1;
                if self.shown < wanted {
                    continue;
                }
                let (w, h) = yuv.dimensions();
                if out.dimensions() != (w as u32, h as u32) {
                    *out = image::RgbaImage::new(w as _, h as _)
                }
                #[cfg(target_arch = "x86_64")]
                if w % 16 == 0 && h % 2 == 0 && is_x86_feature_detected!("avx2") {
                    unsafe { bgra(&yuv, out.as_mut()) };
                    #[cfg(test)]
                    if self.shown == 1 {
                        let mut reference = vec![0; out.len()];
                        yuv.write_rgba8(&mut reference);
                        for px in reference.chunks_exact_mut(4) {
                            px.swap(0, 2);
                        }
                        assert!(reference == out.as_raw().as_slice(), "BGRA pixel mismatch");
                    }
                    return Ok(true);
                }
                yuv.write_rgba8(out.as_mut());
                for p in out.pixels_mut() {
                    p.0.swap(0, 2)
                }
                return Ok(true);
            }
        }
        if self.tail.is_empty() && self.shown < self.count {
            for frame in decoder.flush_remaining().map_err(err)? {
                let (w, h) = frame.dimensions();
                let mut img = image::RgbaImage::new(w as _, h as _);
                frame.write_rgba8(img.as_mut());
                for p in img.pixels_mut() {
                    p.0.swap(0, 2)
                }
                self.tail.push_back(img);
            }
        }
        let prev = self.shown;
        while self.shown < wanted
            && let Some(frame) = self.tail.pop_front()
        {
            *out = frame;
            self.shown += 1;
        }
        Ok(self.shown > prev)
    }
}
#[test]
#[ignore = "private AVC loop regression"]
fn identical_loops() -> R<()> {
    use std::hash::{Hash, Hasher};
    let dir = &crate::folders::fixtures().join("Collection/3148465307");
    let project = json(&dir.join("project.json"))?;
    let mut movie = Movie::open(&local(dir, string(&project["file"]))?)?;
    let mut frame = image::RgbaImage::new(0, 0);
    let mut reference = vec![];
    for cycle in 0..3 {
        for i in (0..movie.count).step_by(2) {
            let t = ((cycle * movie.count + i) as f32 + 0.25) / movie.fps;
            assert!(movie.frame(t, &mut frame)?);
            assert!(!movie.frame(t, &mut frame)?);
            let mut h = std::collections::hash_map::DefaultHasher::new();
            frame.as_raw().hash(&mut h);
            if cycle == 0 {
                reference.push(h.finish());
            } else {
                assert_eq!(
                    reference[i as usize / 2],
                    h.finish(),
                    "frame {i}, cycle {cycle}"
                );
            }
        }
    }
    assert!(movie.starts_with_idr);
    Ok(())
}
