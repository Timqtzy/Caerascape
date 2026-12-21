use super::*;
// The coastal visualizer packs 56 levels into fourteen exact 24-bit words.
struct Coast {
    levels: [f32; 56],
    reference: f32,
    gain: f32,
}
impl Coast {
    fn new(params: &mut Params) -> Self {
        let gain = crate::preferences::CURRENT.with_borrow(|opt| {
            let p = &opt.props;
            for key in [
                "Master", "Hair", "Tuft", "Jacket", "Hem", "Sea", "Foam", "Lights",
            ] {
                params.insert(format!("u_{key}"), vec![num(&p[key.to_lowercase()], 1.)]);
            }
            params.insert("u_Rate".into(), vec![num(&p["rate"], 100.) * 0.01]);
            params.insert(
                "u_Brightness".into(),
                vec![num(&p["clocklight"], 88.) * 0.01],
            );
            if p["visualizer"] == false {
                0.
            } else {
                (num(&p["vizgain"], 100.) * 0.01).clamp(0.1, 1.8)
            }
        });
        Self {
            levels: [0.; 56],
            reference: 0.36,
            gain,
        }
    }
    fn update(&mut self, params: &mut Params, s: &State) {
        use chrono::{Datelike, Local, Timelike};
        let t = Local::now();
        let clock = crate::preferences::CURRENT.with_borrow(|p| p.props["clock"] != false);
        let mut set = |name: &str, value: f32| {
            if let Some(v) = params.get_mut(name).and_then(|a| a.first_mut()) {
                *v = value;
            }
        };
        set(
            "u_Clock",
            if clock {
                (t.hour() * 100 + t.minute()) as f32
            } else {
                -1.
            },
        );
        set(
            "u_Calendar",
            (t.weekday().num_days_from_sunday() * 10000 + t.month() * 100 + t.day()) as f32,
        );
        set("u_Gain", if self.gain > 0. { 1. } else { 0. });
        let bins: [f32; 64] = std::array::from_fn(|i| s.band(i, 64));
        let peak = bins.iter().copied().fold(0., f32::max);
        let target = (0.32 * peak + bins.iter().sum::<f32>() * 0.012).clamp(0.075, 0.7);
        let dt = s.dt.min(0.2);
        self.reference += (target - self.reference)
            * (1. - (-dt / if target > self.reference { 0.085 } else { 0.55 }).exp());
        let scale = 0.38 / (0.16 + self.reference * 0.68);
        let band = |i: usize| {
            bins[i.saturating_sub(1)] * 0.13 + bins[i] * 0.74 + bins[(i + 1).min(63)] * 0.13
        };
        let start = (s.time / 0.16).min(1.);
        let ramp = start * start * (3. - 2. * start);
        for (j, group) in self.levels.chunks_exact_mut(4).enumerate() {
            let mut bits = 0u32;
            for (k, y) in group.iter_mut().enumerate() {
                let x = (j * 4 + k) as f32 * 63. / 55.;
                let i = x as usize;
                let e = band(i) + (band((i + 1).min(63)) - band(i)) * x.fract();
                let level = ramp * (1. - (-3.05 * (e * scale).powf(0.74)).exp());
                *y += (level - *y) * (1. - (-dt / if level > *y { 0.048 } else { 0.126 }).exp());
                bits |= (((*y * self.gain).clamp(0., 1.) * 63.).round() as u32) << (6 * k);
            }
            set(&format!("u_Bands{j:02}"), bits as f32 / 16777216.);
        }
    }
}
pub struct Pass {
    coast: Option<Coast>,
    shader: Shader,
    initialized: bool,
    reactive: Vec<(String, usize, usize, f32, f32)>,
    params: Params,
    inputs: Vec<Tex>,
    target: Option<String>,
    bindings: Vec<(usize, String)>,
    scales: std::sync::Arc<HashMap<String, TargetSize>>,
}
impl Pass {
    pub fn audio(&self) -> bool {
        self.coast.is_some() || !self.reactive.is_empty() || self.shader.audio()
    }
}
#[derive(Clone, Copy)]
struct TargetSize {
    scale: i32,
    fit: i32,
}
impl TargetSize {
    fn dimensions(self, w: i32, h: i32) -> (i32, i32) {
        let longest = w.max(h);
        let axis = |n: i32| {
            if self.fit > 0 && longest > self.fit {
                ((n * self.fit + longest / 2) / longest).max(1)
            } else {
                (n / self.scale).max(1)
            }
        };
        (axis(w), axis(h))
    }
}
#[test]
fn simulation_fit_preserves_aspect() {
    let size = TargetSize { scale: 1, fit: 512 };
    assert_eq!(size.dimensions(1920, 1080), (512, 288));
    assert_eq!(size.dimensions(1080, 1920), (288, 512));
    assert_eq!(size.dimensions(128, 64), (128, 64));
}

fn field(name: &str) -> image::RgbaImage {
    // The caustic shader tiles the cell field separately from its distortion noise.
    let cells = if name.starts_with("pattern/") {
        6
    } else if name == "util/perlin_256" {
        8
    } else {
        16
    };
    let hash = |x: i32, y: i32, k: i32| {
        (x.rem_euclid(cells) as f64 * 127.1 + y.rem_euclid(cells) as f64 * 311.7 + k as f64 * 41.7)
            .sin()
            .mul_add(43758.5453, 0.)
            .rem_euclid(1.)
    };
    image::RgbaImage::from_fn(256, 256, |i, j| {
        let (x, y) = (
            i as f64 * cells as f64 / 256.,
            j as f64 * cells as f64 / 256.,
        );
        let (a, b) = (x as i32, y as i32);
        let mut c = [255; 4];
        if name.starts_with("pattern/") {
            let (mut first, mut second) = (100., 100.);
            for u in a - 1..=a + 1 {
                for v in b - 1..=b + 1 {
                    let r = (x - u as f64 - hash(u, v, 0)).powi(2)
                        + (y - v as f64 - hash(u, v, 1)).powi(2);
                    if r < first {
                        second = first;
                        first = r
                    } else if r < second {
                        second = r
                    }
                }
            }
            let edge = second.sqrt() - first.sqrt();
            c[..3]
                .fill((255. * (-edge * if name.ends_with("local") { 19. } else { 6. }).exp()) as u8)
        } else {
            let smooth = |t: f64| t * t * (3. - 2. * t);
            let s = smooth(x.fract());
            let t = smooth(y.fract());
            for k in 0..3 {
                let row = |j| (1. - s) * hash(a, j, k) + s * hash(a + 1, j, k);
                c[k as usize] = if name == "util/noise" {
                    (random(i + j * 256 + k as u32 * 65536) * 255.) as u8
                } else {
                    let n = (1. - t) * row(b) + t * row(b + 1);
                    // Signed offsets are centered on neutral gray. Limit the
                    // displacement so individual caustic cells do not fold over.
                    (255.
                        * if name == "util/perlin_256" {
                            0.5 + 0.66 * (n - 0.5)
                        } else {
                            n
                        }) as u8
                }
            }
        }
        image::Rgba(c)
    })
}
// DXT5nm encodes horizontal displacement in alpha. Leaving it there
// would make every flat texel shift the backdrop to the right.
fn unpack_normal(image: &mut image::RgbaImage) {
    let mut neutral = false;
    for p in image.pixels().step_by((image.len() / 4096).max(1)) {
        if p[0] < 250 || p[2] > 5 {
            return;
        }
        neutral |= p[3].abs_diff(128) < 4 && p[1].abs_diff(128) < 4;
    }
    if neutral {
        for p in image.pixels_mut() {
            p[0] = p[3];
            p[3] = 255;
        }
    }
}
#[test]
fn packed_normals_preserve_flat_regions() {
    let mut map = image::RgbaImage::from_pixel(2, 1, image::Rgba([255, 129, 0, 129]));
    map.put_pixel(1, 0, image::Rgba([255, 150, 0, 203]));
    unpack_normal(&mut map);
    assert_eq!(map.get_pixel(0, 0).0, [129, 129, 0, 255]);
    assert_eq!(map.get_pixel(1, 0).0, [203, 150, 0, 255]);
    let mut rgb = image::RgbaImage::from_pixel(1, 1, image::Rgba([127, 129, 255, 97]));
    unpack_normal(&mut rgb);
    assert_eq!(rgb.get_pixel(0, 0).0, [127, 129, 255, 97]);
}

pub fn texture_size(w: u32, h: u32) -> (u32, u32) {
    let limit =
        crate::preferences::CURRENT.with_borrow(|v| [u32::MAX, 2048, 1024][v.texture.min(2)]);
    if w.max(h) <= limit {
        return (w, h);
    }
    let scale = limit as f64 / w.max(h) as f64;
    let scaled = |n: u32| (n as f64 * scale).round().max(1.) as u32;
    (scaled(w), scaled(h))
}

pub fn load_normal(gpu: &mut Gpu, dir: &Path, d: &V, name: &str) -> R<Tex> {
    if let Some(&t) = gpu.pool.get(name) {
        return Ok(t);
    }
    let Some(file) = d[format!("materials/{name}.tex")]["url"].as_str() else {
        return load(gpu, dir, d, name);
    };
    let mut image = image::open(local(dir, file)?).map_err(err)?.into_rgba8();
    unpack_normal(&mut image);
    gpu.image(name, &image, false)
}
pub fn load(gpu: &mut Gpu, dir: &Path, d: &V, name: &str) -> R<Tex> {
    if let Some(&t) = gpu.pool.get(name) {
        return Ok(t);
    }
    let data = &d[format!("materials/{name}.tex")];
    if let Some(raw) = data["raw"].as_str() {
        return gpu.raw_map(
            name,
            &local(dir, raw)?,
            num(&data["w"], 0.) as _,
            num(&data["h"], 0.) as _,
        );
    }
    let repeat = [
        "noise", "phase", "normal", "pattern/", "util/", "effects/", "panels",
    ]
    .iter()
    .any(|s| name.contains(s));
    let img = if let Some(file) = data["url"].as_str() {
        let path = local(dir, file)?;
        if let Some(texture) = gpu.stream_png(name, &path, repeat)? {
            return Ok(texture);
        }
        image::open(path).map_err(err)?.into_rgba8()
    } else if let Some(texture) = atlas::load(gpu, dir, name)? {
        return Ok(texture);
    } else if name.starts_with("particle/") {
        image::RgbaImage::from_fn(128, 128, |i, j| {
            let x = i as f32 / 63.5 - 1.;
            let y = j as f32 / 63.5 - 1.;
            let r = x.hypot(y);
            let noise = random(i + j * 128);
            let a = if name.contains("light_shafts") {
                let spread = (1. + y) * 0.5;
                let axis = x / (0.15 + 0.65 * spread);
                let rays = 0.8 + 0.2 * (axis * 32.).cos();
                let gain = if name.ends_with("_6") {
                    0.41 * (1. - spread).powi(2)
                } else {
                    0.08
                };
                gain * rays * (-3.5 * axis * axis).exp() * (1. - y * y).powi(2)
            } else if name.contains("bubble") {
                0.12 * (-6. * r * r).exp() + 0.08 * (-((r - 0.74) * 10.).powi(2)).exp()
            } else if name.contains("ripple") {
                (-((r - 0.8) * 16.).powi(2)).exp() * 0.25
            } else if name.contains("fog") || name.contains("smoke") {
                (1. - r).max(0.).powi(2) * (0.07 + noise * 0.03)
            } else if name.contains("fire") {
                let curl = x + 0.09 * (y * 10.).sin() + 0.04 * (x * 8. + y * 18.).cos();
                let wisps = (0.5 + 0.5 * (curl * 22. + y * 4.).sin()).powi(2);
                (-10. * curl * curl - 4. * y * y).exp() * (0.32 + wisps * 0.28 + noise * 0.16)
            } else if name.ends_with("halo_2") {
                0.86 * (-105. * r * r).exp() + 0.15 * (-16. * r * r).exp()
            } else if name.contains("rain") {
                (-40. * x * x - 6. * y * y).exp() * 0.2
            } else {
                (-12. * r * r).exp() * 0.48
            };
            image::Rgba([255, 255, 255, (a * 255.) as u8])
        })
    } else if matches!(
        name,
        "util/noise"
            | "pattern/voronoi_local"
            | "pattern/voronoi"
            | "util/uniform_256"
            | "util/perlin_256"
            | "util/clouds_256"
    ) {
        field(name)
    } else {
        let c = match name {
            "util/noflow" => 127,
            "util/black" | "" => 0,
            _ => 255,
        };
        image::RgbaImage::from_pixel(1, 1, image::Rgba([c, c, c, 255]))
    };
    let (w, h) = texture_size(img.width(), img.height());
    let img = if img.dimensions() != (w, h) {
        image::imageops::thumbnail(&img, w, h)
    } else {
        img
    };
    gpu.image(name, &img, repeat)
}
fn translate(code: &str, flags: &str, vert: bool) -> String {
    let mut src = code
        .lines()
        .filter(|l| !l.trim_start().starts_with("#include"))
        .collect::<Vec<_>>()
        .join("\n");
    for (a, b) in [
        // A zero exponent requests a constant response. GLSL pow(0,0) is undefined.
        (
            "pow(audioResponse, g_AudioPower)",
            "(g_AudioPower == 0.0 ? 1.0 : pow(audioResponse, g_AudioPower))",
        ),
        (
            "vec3 albedo = texSample2D(g_Texture0, v_TexCoord.xy);",
            "vec3 albedo = texSample2D(g_Texture0, v_TexCoord.xy).rgb;",
        ),
        (
            "abs(v_TexCoord - CAST2(u_offset))",
            "abs(v_TexCoord.xy - CAST2(u_offset))",
        ),
        (
            "int isNormal = step(innerSize.x, 0.001) * step(innerSize.y, 0.001);",
            "int isNormal = int(step(innerSize.x, 0.001) * step(innerSize.y, 0.001));",
        ),
        ("attribute ", "in "),
        ("varying ", if vert { "out " } else { "in " }),
        ("gl_FragColor", "outputColor"),
        ("texture2D(", "texture("),
        ("/ g_Texture0Resolution)", "/ g_Texture0Resolution.xy)"),
        ("uint barFreq1 = frequency", "int barFreq1 = int(frequency)"),
        ("uint barFreq2", "int barFreq2"),
        ("int i = u_MinFreqRange", "int i = int(u_MinFreqRange)"),
        ("max(0, albedo.rgb)", "max(vec3(0.), albedo.rgb)"),
        (
            "(depth < blurPreciseLimit)",
            "float(depth < blurPreciseLimit)",
        ),
        ("*= isLeftChannel;", "*= float(isLeftChannel);"),
        ("*= isRightChannel;", "*= float(isRightChannel);"),
        (
            "const float FEATHER = u_Feather * 0.5;",
            "#define FEATHER (u_Feather * 0.5)\n",
        ),
    ] {
        src = src.replace(a, b)
    }
    if src.contains("float luma(") {
        src = src.replace("luma(", "projectLuma(")
    }
    let src = regex::Regex::new(r"\bsample\b")
        .unwrap()
        .replace_all(&src, "sampleValue");
    format!(
        "#version 330 core\n{}\n{flags}\n{}\n{src}",
        include_str!("shared.glsl"),
        if vert { "" } else { "out vec4 outputColor;" }
    )
}
pub fn passes(gpu: &mut Gpu, dir: &Path, d: &V, o: &V) -> R<Vec<Pass>> {
    let mut result = vec![];
    let black = load(gpu, dir, d, "util/black")?;
    for e in arr(&o["effects"]) {
        if val(&e["visible"]) == false {
            continue;
        }
        let fx = &d[string(&e["file"])];
        let scales = std::sync::Arc::new(
            arr(&fx["fbos"])
                .iter()
                .map(|x| {
                    (
                        string(&x["name"]).to_owned(),
                        TargetSize {
                            scale: num(&x["scale"], 1.).clamp(1., 64.) as i32,
                            fit: num(&x["fit"], 0.).clamp(0., 8192.) as i32,
                        },
                    )
                })
                .collect::<HashMap<_, _>>(),
        );
        for (index, pass) in arr(&fx["passes"]).iter().enumerate() {
            let mat = &d[string(&pass["material"])]["passes"][0];
            let name = string(&mat["shader"]);
            if name.is_empty() {
                continue;
            }
            let props = &e["passes"][index];
            let mut vs = string(&d[format!("shaders/{name}.vert")]).to_owned();
            let fs = string(&d[format!("shaders/{name}.frag")]);
            if fs.contains("varying vec2 v_TexCoord;") && vs.contains("v_TexCoord.xy = a_TexCoord;")
            {
                vs = vs.replace("varying vec4 v_TexCoord;", "varying vec2 v_TexCoord;")
            }
            let mut reactive = Vec::new();
            let mut flags = std::collections::BTreeMap::<String, i32>::new();
            let mut params = Params::new();
            let mut inputs = vec![black; 10];
            let mut paths: [Option<String>; 10] = Default::default();
            for line in vs.lines().chain(fs.lines()) {
                let Some(i) = line.find('{') else { continue };
                let Ok(m) = serde_json::from_str::<V>(&line[i..]) else {
                    continue;
                };
                let key = string(&m["combo"]);
                if line.contains("[COMBO]") {
                    flags.insert(key.into(), num(&m["default"], 0.) as i32);
                    continue;
                }
                let Some(uniform) = line
                    .split("uniform ")
                    .nth(1)
                    .and_then(|s| s.split_whitespace().nth(1))
                    .map(|s| s.trim_end_matches(';'))
                else {
                    continue;
                };
                if line.contains("sampler2D") {
                    let i = uniform.chars().find_map(|c| c.to_digit(10)).unwrap_or(0) as usize;
                    let path = props["textures"][i]
                        .as_str()
                        .or_else(|| mat["textures"][i].as_str());
                    if !key.is_empty() {
                        flags.insert(key.into(), path.is_some() as i32);
                    }
                    if i > 0 {
                        paths[i] = Some(path.unwrap_or(string(&m["default"])).to_owned())
                    }
                } else if let Some(k) = m["material"].as_str() {
                    let x = [
                        &props["constantshadervalues"][k],
                        &mat["constantshadervalues"][k],
                        &m["default"],
                    ]
                    .into_iter()
                    .find(|v| !v.is_null());
                    if let Some(x) = x {
                        let script = string(&x["script"]);
                        if script.contains("audioBuffer.average[sourceFrequency]") {
                            let setting = |name: &str, def: f32| {
                                script
                                    .split_once(name)
                                    .and_then(|(_, tail)| tail.split_once('='))
                                    .and_then(|(_, r)| r.split(';').next())
                                    .and_then(|v| v.trim().parse::<f32>().ok())
                                    .unwrap_or(def)
                            };
                            let resolution =
                                setting("frequencyResolution", 128.).clamp(1., 128.) as usize;
                            let bin = setting("sourceFrequency", 0.).clamp(0., 127.) as usize;
                            reactive.push((
                                uniform.to_owned(),
                                bin.min(resolution - 1),
                                resolution,
                                setting("smoothingRate", 1.7),
                                setting("smoothValue", num(x, 0.1)),
                            ));
                        }
                        params.insert(uniform.to_owned(), numbers(x));
                    }
                }
            }
            for obj in [mat, props] {
                if let Some(combos) = obj["combos"].as_object() {
                    for (k, v) in combos {
                        flags.insert(k.clone(), num(v, 0.) as _);
                    }
                }
            }
            let flags = flags
                .into_iter()
                .filter(|(k, _)| {
                    !k.is_empty()
                        && k.bytes()
                            .all(|c| c.is_ascii_uppercase() || c == b'_' || c.is_ascii_digit())
                })
                .map(|(k, v)| format!("#define {k} {v}\n"))
                .collect::<String>();
            let shader = gpu
                .shader(&translate(&vs, &flags, true), &translate(fs, &flags, false))
                .map_err(|msg| format!("{name}: {msg}"))?;
            // Shader combinations can remove masks and secondary samplers.
            // Resolution uniforms still count as texture dependencies.
            for (index, path) in paths.into_iter().enumerate() {
                if let Some(name) = path
                    && shader.uses_texture(index)
                {
                    inputs[index] = load(gpu, dir, d, &name)?;
                }
            }
            let bindings = arr(&pass["bind"])
                .iter()
                .map(|b| (num(&b["index"], 0.) as usize, string(&b["name"]).to_owned()))
                .collect();
            result.push(Pass {
                coast: (name == "effects/shiokaze_ultra").then(|| Coast::new(&mut params)),
                initialized: false,
                reactive,
                shader,
                params,
                inputs,
                target: pass["target"].as_str().map(str::to_owned),
                bindings,
                scales: scales.clone(),
            })
        }
    }
    Ok(result)
}
pub fn apply(
    g: &mut Gpu,
    passes: &mut [Pass],
    mut src: Tex,
    id: i64,
    s: &State,
    footprint: (i32, i32),
) -> R<Tex> {
    // Preserve the source detail required by enlarged meshes through every pass.
    let (w, h) = if src.w == 1 && src.h == 1 && !passes.is_empty() {
        (
            footprint.0.clamp(1, g.screen.w.max(1920)),
            footprint.1.clamp(1, g.screen.w.max(1920)),
        )
    } else {
        (
            src.w.min(g.screen.w.max(footprint.0)),
            src.h.min(g.screen.h.max(footprint.1)),
        )
    };
    let mut i = 0;
    for p in passes {
        if let Some(c) = &mut p.coast {
            c.update(&mut p.params, s);
        }
        for (k, bin, resolution, rate, current) in &mut p.reactive {
            let a = s.band(*bin, *resolution);
            *current += (a - *current) * (s.dt * *rate).clamp(0., 1.);
            if let Some(v) = p.params.get_mut(k).and_then(|v| v.first_mut()) {
                *v = *current;
            }
        }
        let named = |g: &mut Gpu, key: &str| {
            let (width, height) = p
                .scales
                .get(key)
                .map_or((w, h), |size| size.dimensions(w, h));
            g.target(&format!("{id}/{key}"), width, height)
        };

        let dst = if let Some(k) = &p.target {
            named(g, k)?
        } else {
            i += 1;
            g.target(if i % 2 == 1 { "ping" } else { "pong" }, w, h)?
        };
        p.inputs[0] = src;
        for (j, key) in &p.bindings {
            if let Some(t) = p.inputs.get_mut(*j) {
                *t = if key == "previous" {
                    src
                } else {
                    named(g, key)?
                };
            }
        }
        g.draw(
            &p.shader,
            &p.inputs,
            dst,
            &QUAD,
            &[],
            0,
            [1.; 4],
            Some((&p.params, s)),
        );
        if !p.initialized && p.coast.is_none() {
            p.shader.keep_dynamic(&p.reactive);
            p.initialized = true;
        }
        if p.target.is_none() {
            src = dst
        }
    }
    Ok(src)
}
