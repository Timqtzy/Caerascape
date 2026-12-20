//! Native sticker stage. Only local image assets are loaded.
use super::*;
use image::AnimationDecoder;
const CLIPS: [&str; 20] = [
    "Femme1", "Femme2", "Femme3", "Femme4", "Femme5", "Double", "Femme6", "Femme7", "Femme8",
    "Femme10", "Femme11", "Femme12", "Femme13", "Loop", "Cups", "Femme17", "Femme18", "Femme16",
    "Bounce", "Chaos",
];
struct Sticker {
    index: usize,
    frames: image::Frames<'static>,
    until: f32,
    texture: Option<Tex>,
}
impl Sticker {
    fn open(dir: &Path, i: usize, now: f32) -> R<Self> {
        let f =
            std::fs::File::open(dir.join("art").join(format!("{}.gif", CLIPS[i]))).map_err(err)?;
        let decoder =
            image::codecs::gif::GifDecoder::new(std::io::BufReader::new(f)).map_err(err)?;
        use image::ImageDecoder;
        if decoder.dimensions() != (480, 480) {
            return Err("Unexpected sticker dimensions".into());
        }
        Ok(Self {
            index: i,
            frames: decoder.into_frames(),
            until: now,
            texture: None,
        })
    }
    fn tick(&mut self, g: &mut Gpu, dir: &Path, key: &str, now: f32) -> R<Tex> {
        if self.until < now - 0.5 {
            self.until = now;
        }
        let mut latest = None;
        for _ in 0..24 {
            if self.until > now {
                break;
            }
            let Some(f) = self.frames.next() else {
                *self = Self::open(dir, self.index, self.until)?;
                continue;
            };
            let frame = f.map_err(err)?;
            let (n, d) = frame.delay().numer_denom_ms();
            let ms = n as f32 / d as f32;
            self.until += if ms <= 10. { 0.1 } else { ms * 0.001 };
            latest = Some(frame.into_buffer());
        }
        if let Some(img) = latest {
            self.texture = Some(g.image(key, &img, false)?);
        }
        self.texture.ok_or("Missing sticker frame".into())
    }
}
pub struct Shelf {
    dir: PathBuf,
    sprites: [Sticker; 3],
    wall: Shader,
    params: Params,
    down: bool,
    drag: Option<(usize, [f32; 2])>,
    pos: [[f32; 2]; 3],
    scale: f32,
    rhythm: Option<script::Script>,
    velocity: [[f32; 2]; 3],
}
impl Shelf {
    pub fn open(g: &mut Gpu, dir: &Path) -> R<Self> {
        let wall=g.shader("#version 330 core\nin vec2 a_Position;in vec2 a_TexCoord;out vec2 uv;void main(){uv=a_TexCoord;gl_Position=vec4(a_Position,0,1);}",include_str!("shelf.glsl"))?;
        let (color, ripple, scale) = crate::preferences::CURRENT.with_borrow(|o| {
            let c = &o.props["backgroundcolor"];
            (
                if c.is_string() {
                    vec3(c, 0.)
                } else {
                    [0.42, 0.18, 0.29]
                },
                o.props["ripples"] != false,
                num(&o.props["shelfscale"], 100.) * 0.01,
            )
        });
        let params = Params::from([
            ("base".into(), color.to_vec()),
            ("index".into(), vec![0.]),
            (
                "tap".into(),
                vec![0., 0., -10., if ripple { 1. } else { 0. }],
            ),
        ]);
        let rhythm = if dir.join("timing.json").is_file() {
            let mut code = include_str!("rhythm.js").to_owned();
            code.push_str(&format!(
                "\nconst timing={};\n",
                json(&dir.join("timing.json"))?
            ));
            for file in ["meter.js", "score.js", "tempo.js"] {
                code.push_str(&std::fs::read_to_string(dir.join(file)).map_err(err)?);
                code.push('\n');
            }
            Some(script::Script::open(code)?)
        } else {
            None
        };
        Ok(Self {
            rhythm,
            velocity: [[0.13, 0.17], [-0.16, 0.19], [0.14, -0.18]],
            dir: dir.to_owned(),
            wall,
            params,
            down: false,
            drag: None,
            scale: scale.clamp(0.35, 1.6),
            pos: [[0.17, 0.37], [0.5, 0.55], [0.83, 0.37]],
            sprites: [
                Sticker::open(dir, 2, 0.)?,
                Sticker::open(dir, 0, 0.)?,
                Sticker::open(dir, 12, 0.)?,
            ],
        })
    }
    pub fn draw(&mut self, g: &mut Gpu, s: &State) -> R<()> {
        if s.down && !self.down {
            let tap = self.params.get_mut("tap").unwrap();
            tap[..3].copy_from_slice(&[s.mouse[0], s.mouse[1], s.time]);
            self.drag = [1, 2, 0]
                .into_iter()
                .find(|&i| {
                    let p = self.pos[i];
                    let r = if i == 1 { 875. } else { 505. } * self.scale / 2160.;
                    (s.mouse[0] - p[0]).abs() < r * 0.5625 && (s.mouse[1] - p[1]).abs() < r
                })
                .map(|i| (i, s.mouse));
            if s.mouse[1] < 0.14 && (s.mouse[0] - 0.5).abs() < 0.18 {
                self.drag = None;
                let index = self.sprites[1].index;
                let dot = ((s.mouse[0] - 0.5) * 1.778 + 0.19) / 0.02;
                let i = if (-0.5..19.5).contains(&dot) {
                    dot.round() as usize
                } else if s.mouse[0] < 0.5 {
                    (index + CLIPS.len() - 1) % CLIPS.len()
                } else {
                    (index + 1) % CLIPS.len()
                };
                self.sprites[1] = Sticker::open(&self.dir, i, 0.)?;
            } else if self.drag.is_none() {
                self.next(1, s.time)?;
            }
        }
        if let Some((i, start)) = self.drag {
            if s.down {
                if self.down {
                    for k in 0..2 {
                        self.pos[i][k] =
                            (self.pos[i][k] + s.mouse[k] - s.prev[k]).clamp(0.06, 0.94);
                    }
                }
            } else {
                if (start[0] - s.mouse[0]).hypot(start[1] - s.mouse[1]) < 0.014 {
                    self.next(i, s.time)?;
                }
                self.drag = None;
            }
        }
        self.down = s.down;
        g.clear([0.; 3]);
        let ages: [f32; 3] = if let Some(rhythm) = &self.rhythm {
            let bins: Vec<f32> = (0..64)
                .map(|i| (s.spectrum[0][i] + s.spectrum[1][i]) * 0.5)
                .collect();
            rhythm.tick(serde_json::json!([
                s.time * 1000.,
                s.dt.min(0.12) * 1000.,
                bins,
                self.sprites.each_ref().map(|a| a.index)
            ]))?
        } else {
            [s.time; 3]
        };
        let mut textures = [g.screen; 3];
        for (i, sticker) in self.sprites.iter_mut().enumerate() {
            if CLIPS[sticker.index] == "Bounce" && self.drag.is_none_or(|(j, _)| i != j) {
                let half = (if i == 1 { 875. } else { 505. }) * self.scale;
                for (k, r) in [half / 3840., half / 2160.].into_iter().enumerate() {
                    let min = if k == 1 { 0.14 } else { 0. };
                    let margin = r.min((1. - min) * 0.49);
                    let v = &mut self.velocity[i][k];
                    let x = self.pos[i][k] + *v * s.dt.min(0.12);
                    self.pos[i][k] = x.clamp(min + margin, 1. - margin);
                    if x != self.pos[i][k] {
                        *v = if x < min + margin { v.abs() } else { -v.abs() };
                    }
                }
            }
            textures[i] = sticker.tick(g, &self.dir, ["left", "center", "right"][i], ages[i])?;
        }
        if let Some(index) = self.params.get_mut("index") {
            index[0] = self.sprites[1].index as f32;
        }
        g.draw(
            &self.wall,
            &textures,
            g.screen,
            &QUAD,
            &[],
            0,
            [1.; 4],
            Some((&self.params, s)),
        );
        for i in [0, 2, 1] {
            let [x, y] = self.pos[i];
            let side = if i == 1 { 1750. } else { 1010. } * self.scale;
            g.paint(
                textures[i],
                &quad(x * 3840., y * 2160. + s.band(i, 16) * 30., side, side, 0.),
                &[],
                [1.; 4],
                1,
            );
        }
        Ok(())
    }
    fn next(&mut self, i: usize, _time: f32) -> R<()> {
        let next = (self.sprites[i].index + 1) % CLIPS.len();
        self.sprites[i] = Sticker::open(&self.dir, next, 0.)?;
        Ok(())
    }
}

#[test]
#[ignore = "private Workshop interaction test"]
fn new_sticker_controls() -> R<()> {
    let mut g = Gpu::open()?;
    let dir = Path::new("Caerascape-Native/Collection/3855712186");
    let mut stage = Shelf::open(&mut g, dir)?;
    let mut s = State::default();
    for (x, y, down) in [(0.5, 0.55, true), (0.6, 0.6, true), (0.6, 0.6, false)] {
        s.prev = s.mouse;
        s.mouse = [x, y];
        s.down = down;
        s.time += 0.066;
        stage.draw(&mut g, &s)?;
    }
    assert!((stage.pos[1][0] - 0.6).abs() < 0.001);
    assert_eq!(stage.sprites[1].index, 0);
    for i in 1..=CLIPS.len() {
        for down in [true, false] {
            s.down = down;
            s.time += 0.067;
            stage.draw(&mut g, &s)?;
        }
        assert_eq!(stage.sprites[1].index, i % CLIPS.len());
    }
    assert!(stage.rhythm.is_some());
    s.mouse = [0.5 + 0.17 / 1.778, 0.07];
    s.down = true;
    stage.draw(&mut g, &s)?;
    assert_eq!(stage.sprites[1].index, 18);
    s.down = false;
    s.dt = 1. / 15.;
    let origin = stage.pos[1];
    for i in 0..160 {
        s.time += s.dt;
        s.spectrum = [[if i % 8 == 0 { 0.9 } else { 0.01 }; 128]; 2];
        stage.draw(&mut g, &s)?;
    }
    assert_ne!(stage.pos[1], origin);
    assert_eq!(g.pool.len(), 3);
    Ok(())
}
