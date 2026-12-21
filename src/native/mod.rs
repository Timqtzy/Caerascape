mod atlas;
mod audio;
#[cfg(windows)]
mod composition;
mod context;
#[cfg(windows)]
mod sprites;

pub(crate) fn software_renderer(renderer: &str) -> bool {
    let name = renderer.to_ascii_lowercase();
    [
        "llvmpipe",
        "softpipe",
        "swrast",
        "software rasterizer",
        "swiftshader",
    ]
    .iter()
    .any(|driver| name.contains(driver))
}

#[test]
fn recognizes_cpu_renderers() {
    assert!(software_renderer(
        "OpenGL 4.6 · llvmpipe (LLVM 23.1.5, 256 bits)"
    ));
    assert!(software_renderer("Mesa Softpipe"));
    assert!(!software_renderer("NVIDIA GeForce RTX 3050/PCIe/SSE2"));
    assert!(!software_renderer("Mesa Intel(R) UHD Graphics"));
}

pub(crate) fn check_graphics() -> Result<String, String> {
    use glow::HasContext;
    let (_surface, gl) = context::Surface::open()?;
    let version = gl.version();
    if (version.major, version.minor) < (3, 3) {
        return Err(format!(
            "OpenGL {}.{} detected",
            version.major, version.minor
        ));
    }
    Ok(format!(
        "OpenGL {}.{} · {}",
        version.major,
        version.minor,
        unsafe { gl.get_parameter_string(glow::RENDERER) }
    ))
}

mod dance;
mod script;
#[cfg(windows)]
#[test]
#[ignore = "private local MP4"]
fn loose_video() -> R<()> {
    let file = &crate::folders::fixtures().join("Collection/3839711244/4K30FPS10S_fps60.mp4");
    let mut r = Renderer::open(file, true, 1.)?;
    assert!(matches!(r.engine, Engine::SystemVideo(_)));
    let mut out = image::RgbaImage::new(1, 1);
    let mut last = Vec::new();
    for time in [0., 0.3, 9.8, 10.3, 10.6] {
        assert!(r.tick(time, None, &mut out)?, "frame {time}");
        assert_eq!(out.width() * 2, out.height() * 3);
        let sample = out
            .as_raw()
            .iter()
            .step_by(997)
            .copied()
            .collect::<Vec<_>>();
        assert_ne!(sample, last);
        last = sample;
    }
    Ok(())
}
mod fx;
mod gpu;
mod lighting;
#[cfg(windows)]
mod loopback;
#[cfg(windows)]
mod mf;
mod movie;
mod rig;
mod shelf;
mod spine;
use gpu::*;
use serde_json::Value as V;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};
pub(crate) type Present<'a> = Option<&'a dyn Fn(&[u8]) -> Result<(), String>>;
type R<T> = Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn local(dir: &Path, name: &str) -> R<PathBuf> {
    if name.contains(['/', '\\', ':']) || name == ".." || name == "." || name.is_empty() {
        return Err("Invalid project filename".into());
    }
    Ok(dir.join(name))
}
fn json(p: &Path) -> R<V> {
    serde_json::from_str(
        std::fs::read_to_string(p)
            .map_err(err)?
            .trim_start_matches('\u{feff}'),
    )
    .map_err(err)
}
fn val(v: &V) -> &V {
    v.get("value").unwrap_or(v)
}
fn arr(v: &V) -> &[V] {
    v.as_array().map_or(&[], Vec::as_slice)
}
fn string(v: &V) -> &str {
    val(v).as_str().unwrap_or_default()
}
fn num(v: &V, default: f32) -> f32 {
    let x = val(v);
    x.as_f64()
        .map(|n| n as f32)
        .or_else(|| x.as_bool().map(|b| b as u8 as f32))
        .unwrap_or(default)
}
fn numbers(v: &V) -> Vec<f32> {
    match val(v) {
        V::String(x) => x.split([' ', ',']).filter_map(|s| s.parse().ok()).collect(),
        V::Array(a) => a.iter().map(|v| num(v, 0.)).collect(),
        _ => vec![num(v, 0.)],
    }
}
fn vec3(v: &V, d: f32) -> [f32; 3] {
    let mut a = [d; 3];
    match val(v) {
        V::String(x) => {
            for (out, n) in a
                .iter_mut()
                .zip(x.split([' ', ',']).filter_map(|s| s.parse::<f32>().ok()))
            {
                *out = n
            }
        }
        V::Array(x) => {
            for (out, n) in a.iter_mut().zip(x) {
                *out = num(n, 0.)
            }
        }
        V::Null => {}
        x => a[0] = num(x, 0.),
    }
    a
}
fn random(n: u32) -> f32 {
    let n = (n ^ 0xa8d29151).wrapping_mul(0x7feb352d);
    let n = (n ^ (n >> 15)).wrapping_mul(0x846ca68b);
    (n ^ (n >> 16)) as f32 / u32::MAX as f32
}
#[test]
#[ignore = "private shader collection"]
fn shaders() {
    let mut failures = vec![];
    let mut total = 0;
    for e in std::fs::read_dir(crate::folders::fixtures().join("Collection"))
        .unwrap()
        .flatten()
    {
        let p = e.path();
        if !p.join("resources.json").is_file() {
            continue;
        }
        let d = json(&p.join("resources.json")).unwrap();
        let mut g = Gpu::open().unwrap();
        let mut n = 0;
        for o in arr(&d["scene.json"]["objects"]) {
            if o["image"].is_null() {
                continue;
            }
            match fx::passes(&mut g, &p, &d, o) {
                Ok(ps) => n += ps.len(),
                Err(msg) => failures.push(msg),
            }
        }
        total += n;
        println!("{p:?} {n} passes")
    }
    println!("Compiled {total} passes");
    assert!(total >= 178);
    failures.sort();
    failures.dedup();
    assert!(failures.is_empty(), "{failures:#?}");
}

mod layers;
mod particles;
use layers::{Scene, Transform, quad};
enum Engine {
    #[cfg(windows)]
    Sprites(Box<sprites::Stage>),
    #[cfg(windows)]
    SystemVideo(mf::Reader),
    Video(movie::Movie, Option<Gpu>),
    Scene(Gpu, Scene),
    Web(Gpu, spine::Model),
    Shelf(Gpu, shelf::Shelf),
}
pub struct Renderer {
    #[cfg(windows)]
    system: Option<loopback::Loopback>,
    #[cfg(windows)]
    retry_output: Option<std::time::Instant>,
    engine: Engine,
    state: State,
    audio: audio::Audio,
    dir: PathBuf,
}
impl Renderer {
    #[cfg(windows)]
    pub(crate) fn desktop_gpu(&mut self) -> Option<&mut Gpu> {
        match &mut self.engine {
            Engine::Scene(g, _) | Engine::Shelf(g, _) | Engine::Web(g, _) if g.attached() => {
                Some(g)
            }
            _ => None,
        }
    }
    #[cfg(windows)]
    pub fn attach(
        &mut self,
        hwnd: *mut std::ffi::c_void,
        s: &crate::Settings,
        exact: bool,
    ) -> R<()> {
        match &mut self.engine {
            Engine::Scene(g, _) | Engine::Shelf(g, _) | Engine::Web(g, _) => {
                g.attach(hwnd, s, exact)
            }
            _ => Ok(()),
        }
    }
    #[cfg(test)]
    pub fn open(path: &Path, mute: bool, speed: f32) -> R<Self> {
        Self::open_for_display(
            path,
            mute,
            speed,
            #[cfg(windows)]
            None,
        )
    }
    #[cfg(windows)]
    pub(crate) fn sprite_stage(&mut self) -> Option<&mut sprites::Stage> {
        if let Engine::Sprites(stage) = &mut self.engine {
            Some(stage)
        } else {
            None
        }
    }
    #[cfg(windows)]
    pub fn d3d(&self) -> bool {
        match &self.engine {
            Engine::Scene(g, _) | Engine::Shelf(g, _) | Engine::Web(g, _) => g.dx.is_some(),
            Engine::SystemVideo(m) => m.video.is_some(),
            _ => self.sprites(),
        }
    }
    #[cfg(windows)]
    pub fn sprites(&self) -> bool {
        matches!(self.engine, Engine::Sprites(_))
    }
    pub fn open_for_display(
        path: &Path,
        mute: bool,
        speed: f32,
        #[cfg(windows)] surface: Option<*mut std::ffi::c_void>,
    ) -> R<Self> {
        #[cfg(windows)]
        if surface.is_some() {
            match Self::open_backend(path, mute, speed, surface) {
                Ok(renderer) => return Ok(renderer),
                Err(e) => eprintln!("D3D11 unavailable: {e}. Using the compatibility renderer."),
            }
        }
        Self::open_backend(
            path,
            mute,
            speed,
            #[cfg(windows)]
            None,
        )
    }
    fn open_backend(
        path: &Path,
        mute: bool,
        speed: f32,
        #[cfg(windows)] surface: Option<*mut std::ffi::c_void>,
    ) -> R<Self> {
        let gpu = || {
            #[cfg(windows)]
            if let Some(hwnd) = surface {
                return Gpu::direct(hwnd);
            }
            Gpu::open()
        };
        #[cfg(windows)]
        let extra_passes = crate::preferences::CURRENT.with_borrow(|p| p.aa || p.lighting());
        let direct = crate::video(path);
        let package = crate::ext(path) == "pkg";
        let p = if package {
            serde_json::json!({"type":"scene"})
        } else if direct {
            serde_json::json!({"type":"video","file":path.file_name().and_then(|s|s.to_str()).unwrap_or_default()})
        } else {
            json(path)?
        };
        let dir = path.parent().ok_or("Missing collection folder")?;
        let engine = match string(&p["type"]).to_lowercase().as_str() {
            "video" => {
                let file = if direct {
                    path.to_owned()
                } else {
                    local(dir, string(&p["file"]))?
                };
                let software = || -> R<Engine> {
                    Ok(Engine::Video(
                        movie::Movie::open(&file)?,
                        if crate::preferences::CURRENT.with_borrow(|p| {
                            p.aa || p.lighting() && (p.relief > 0 || p.volume_light > 0)
                        }) {
                            Some(Gpu::open()?)
                        } else {
                            None
                        },
                    ))
                };
                #[cfg(windows)]
                if let Some(hwnd) = surface.filter(|_| !direct && !extra_passes) {
                    Engine::SystemVideo(mf::Reader::open_on(&file, Some(hwnd)).map_err(err)?)
                } else if direct || dir.ends_with("3839711244") {
                    match mf::Reader::open(&file) {
                        Ok(reader) => Engine::SystemVideo(reader),
                        Err(e) => software().map_err(|_| {
                            format!(
                                "Windows could not decode {}. Check the installed video codec. {e}",
                                file.display()
                            )
                        })?,
                    }
                } else {
                    software()?
                }
                #[cfg(not(windows))]
                software()?
            }
            "web" if dir.join("art/Femme1.gif").is_file() => {
                let mut g = gpu()?;
                let shelf = shelf::Shelf::open(&mut g, dir)?;
                Engine::Shelf(g, shelf)
            }
            "web" => {
                let mut g = gpu()?;
                let model = spine::Model::open(&mut g, dir)?;
                Engine::Web(g, model)
            }
            #[cfg(windows)]
            "scene"
                if let Some(hwnd) = surface
                    && dir.ends_with("3854448174")
                    && !extra_passes
                    && !package
                    && let Ok(stage) = sprites::Stage::open(dir, hwnd) =>
            {
                Engine::Sprites(Box::new(stage))
            }
            "scene" => {
                let mut g = gpu()?;
                let scene = if package {
                    Scene::open_coast(&mut g, path)?
                } else {
                    Scene::open(&mut g, dir)?
                };
                Engine::Scene(g, scene)
            }
            _ => return Err("Unsupported live project".into()),
        };
        let reactive = matches!(&engine, Engine::Shelf(..))
            || matches!(&engine,Engine::Scene(_,scene) if scene.reactive);
        #[cfg(windows)]
        let reactive = reactive || matches!(engine, Engine::Sprites(_));
        let music = match &engine {
            #[cfg(windows)]
            Engine::Sprites(stage) => stage.plan.music.clone(),
            #[cfg(windows)]
            Engine::SystemVideo(_) => Some((
                if direct {
                    path.to_owned()
                } else {
                    local(dir, string(&p["file"]))?
                },
                1.,
            )),
            Engine::Shelf(..) => None,
            Engine::Scene(_, m) => m.music.clone(),
            Engine::Web(..) => Some((
                dir.join("assets/audio/Theme_299.ogg"),
                crate::preferences::CURRENT.with_borrow(|p| num(&p.props["bgmvolume"], 20.) / 100.),
            )),
            Engine::Video(..) => Some((local(dir, string(&p["file"]))?, 1.)),
        };
        #[cfg(not(windows))]
        let analyze_music = reactive;
        #[cfg(windows)]
        let system = crate::preferences::CURRENT.with_borrow(|p| {
            if reactive && p.loopback {
                loopback::Loopback::open(p.reload).ok()
            } else {
                None
            }
        });
        #[cfg(windows)]
        let analyze_music = reactive && system.is_none();
        Ok(Self {
            state: State::default(),
            #[cfg(windows)]
            system,
            #[cfg(windows)]
            retry_output: None,
            audio: audio::Audio::start(
                music,
                mute,
                speed,
                analyze_music,
                dir.ends_with("3854448174"),
            ),
            engine,
            dir: dir.to_owned(),
        })
    }
    #[cfg(windows)]
    pub fn vram_kib(&self) -> Option<i32> {
        match &self.engine {
            Engine::Shelf(g, _)
            | Engine::Scene(g, _)
            | Engine::Web(g, _)
            | Engine::Video(_, Some(g)) => g.vram_kib(),
            _ => None,
        }
    }
    #[cfg(windows)]
    pub fn pause(&self, value: bool) {
        self.audio
            .paused
            .store(value, std::sync::atomic::Ordering::Relaxed);
    }
    #[cfg(test)]
    pub fn tick(
        &mut self,
        time: f32,
        point: Option<crate::bridge::Pointer>,
        out: &mut image::RgbaImage,
    ) -> R<bool> {
        self.tick_to(time, point, out, None)
    }
    pub fn tick_to(
        &mut self,
        time: f32,
        point: Option<crate::bridge::Pointer>,
        out: &mut image::RgbaImage,
        present: Present<'_>,
    ) -> R<bool> {
        let s = &mut self.state;
        #[cfg(windows)]
        if self
            .retry_output
            .is_some_and(|at| std::time::Instant::now() >= at)
        {
            self.system = loopback::Loopback::open(true).ok();
            self.retry_output = self
                .system
                .is_none()
                .then(|| std::time::Instant::now() + std::time::Duration::from_secs(2));
        }
        #[cfg(windows)]
        if let Some(system) = &mut self.system {
            if crate::preferences::CURRENT
                .with_borrow(|p| system.update(&mut s.spectrum, p))
                .is_err()
            {
                // Device removal must never shut down the desktop renderer.
                self.system = None;
                self.retry_output = crate::preferences::CURRENT.with_borrow(|p| {
                    p.reload
                        .then(|| std::time::Instant::now() + std::time::Duration::from_secs(2))
                });
                s.spectrum = [[0.; 128]; 2];
            }
        } else {
            s.spectrum = *self.audio.spectrum.lock().unwrap();
        }
        #[cfg(not(windows))]
        {
            s.spectrum = *self.audio.spectrum.lock().unwrap();
        }
        s.dt = (time - s.time).max(0.);
        s.time = time;
        s.prev = s.mouse;
        if let Some((x, y, down)) = point {
            s.mouse = [x as f32 / 1600., 1. - y as f32 / 900.];
            s.down = down
        } else {
            s.down = false
        }
        match &mut self.engine {
            #[cfg(windows)]
            Engine::Sprites(stage) => {
                stage.render(s, out, present.is_none())?;
                if let Some((file, gain)) = stage.plan.dance.cue() {
                    self.audio.play(file, gain);
                }
            }
            #[cfg(windows)]
            Engine::SystemVideo(m) => return m.present(time, out, present.is_none()).map_err(err),
            Engine::Video(m, g) => {
                if !m.frame(time, out)? {
                    return Ok(false);
                }
                if let Some(g) = g {
                    g.video_light(out)?;
                }
            }
            Engine::Scene(g, scene) => {
                scene.draw(g, s)?;
                if let Some((file, gain)) = scene.cue() {
                    self.audio.play(file, gain);
                }
                g.finish_to(out, present)?
            }
            Engine::Shelf(g, stage) => {
                stage.draw(g, s)?;
                g.finish_to(out, present)?;
            }
            Engine::Web(g, model) => {
                let state = State {
                    mouse: [s.mouse[0], 1. - s.mouse[1]],
                    ..*s
                };
                model.draw(g, &state)?;
                for cue in model.cues.lock().unwrap().drain(..) {
                    if crate::preferences::CURRENT.with_borrow(|p| p.props["voicelines"] != false)
                        && let Some(suffix) = cue.strip_prefix("CH0295_")
                        && suffix
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    {
                        self.audio.cue(
                            self.dir
                                .join("assets/audio")
                                .join(format!("CH0295_{}.ogg", suffix.to_lowercase())),
                        );
                    }
                }
                g.finish_to(out, present)?
            }
        }
        Ok(true)
    }
}
#[test]
#[ignore = "private native playback"]
fn frames() {
    let mut errors = vec![];
    for e in std::fs::read_dir(crate::folders::fixtures().join("Collection"))
        .unwrap()
        .flatten()
    {
        let path = e.path();
        let name = path.file_name().unwrap().to_string_lossy();
        println!("Testing {name}");
        let result = (|| -> R<()> {
            let mut r = Renderer::open(&path.join("project.json"), true, 1.)?;
            let mut img = image::RgbaImage::new(1, 1);
            let web = name == "3531814034";
            let mut first = None;
            let mut changed = false;
            for i in 0..if web { 165 } else { 4 } {
                let t = if web {
                    i as f32 * 0.15
                } else if name == "3148465307" {
                    i as f32 * 0.1
                } else {
                    i as f32 * 1.7
                };
                if !r.tick(t, Some((940, 710, i == 145)), &mut img)? {
                    continue;
                }
                if let Some(initial) = &first {
                    if initial != &img {
                        changed = true;
                    }
                } else {
                    first = Some(img.clone())
                }
                if i == 3 || i == 151 {
                    let mut small = image::imageops::thumbnail(&img, 480, 270);
                    for p in small.pixels_mut() {
                        p.0.swap(0, 2)
                    }
                    small
                        .save(format!("target/native-{name}-{i}.png"))
                        .map_err(err)?;
                }
            }
            if !changed {
                return Err(format!("No moving frames for {name}"));
            }
            if let Engine::Web(_, model) = &r.engine {
                assert!(model.dialogue_triggered(), "Spine dialogue event missing")
            }
            Ok(())
        })();
        if let Err(msg) = result {
            println!("{msg}");
            errors.push((name.to_string(), msg))
        }
    }
    assert!(errors.is_empty(), "{errors:?}")
}

#[test]
#[ignore = "private collection, synthetic audio response"]
fn reactive_frames() -> R<()> {
    for id in ["3362788632", "3608852543", "3614775101"] {
        let path = crate::folders::fixtures()
            .join("Collection")
            .join(id)
            .join("project.json");
        let mut r = Renderer::open(&path, true, 1.)?;
        let Engine::Scene(g, scene) = &mut r.engine else {
            unreachable!()
        };
        let mut out = image::RgbaImage::new(0, 0);
        for i in 0..=1 {
            let s = State {
                time: 4.,
                dt: 0.016,
                spectrum: [[i as f32 * 0.30; 128]; 2],
                ..Default::default()
            };
            scene.draw(g, &s)?;
            g.finish_frame(&mut out)?;
            let mut small = image::imageops::thumbnail(&out, 480, 270);
            for px in small.pixels_mut() {
                px.0.swap(0, 2);
            }
            small
                .save(format!("target/react-{id}-{i}.png"))
                .map_err(err)?;
        }
    }
    Ok(())
}
#[cfg(windows)]
#[test]
#[ignore = "local Windows playback diagnostics"]
fn resident_memory() -> R<()> {
    sample("start");
    for id in ["3653641024", "3148465307", "3148465307", "3653641024"] {
        crate::preferences::CURRENT
            .with_borrow_mut(|o| o.win_decoder = std::env::var_os("CAERASCAPE_TEST_MF").is_some());
        let path = crate::folders::fixtures()
            .join("Collection")
            .join(id)
            .join("project.json");
        let mut r = Renderer::open(&path, true, 1.)?;
        sample(id);
        let mut out = image::RgbaImage::new(0, 0);
        let start = std::time::Instant::now();
        for i in 0..90 {
            r.tick(i as f32 / 15., None, &mut out)?;
            if i == 0 || i == 89 {
                sample("frame");
            }
        }
        println!("elapsed {:?}", start.elapsed());
        drop(r);
        drop(out);
        sample("drop");
    }
    Ok(())
}

#[cfg(all(test, windows))]
#[test]
#[ignore = "one private local project per process, GPU required"]
fn playback_audit() -> R<()> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::{ProcessStatus::*, Threading::*};
    let Ok(id) = std::env::var("CAERASCAPE_AUDIT_ID") else {
        return Ok(());
    };
    assert!(id.len() == 10 && id.bytes().all(|b| b.is_ascii_digit()));
    fn counters() -> (u64, usize, usize) {
        unsafe {
            let mut times = [FILETIME::default(); 4];
            let [a, b, c, d] = &mut times;
            let handle = GetCurrentProcess();
            assert_ne!(GetProcessTimes(handle, a, b, c, d), 0);
            let mut m = PROCESS_MEMORY_COUNTERS_EX::default();
            let size = std::mem::size_of_val(&m);
            assert_ne!(
                GetProcessMemoryInfo(
                    handle,
                    (&mut m as *mut PROCESS_MEMORY_COUNTERS_EX).cast(),
                    size as _
                ),
                0
            );
            (
                times[2..]
                    .iter()
                    .map(|v| ((v.dwHighDateTime as u64) << 32) | v.dwLowDateTime as u64)
                    .sum(),
                m.WorkingSetSize,
                m.PrivateUsage,
            )
        }
    }
    let path = crate::folders::fixtures()
        .join("Collection")
        .join(&id)
        .join("project.json");
    let mut r = Renderer::open(&path, true, 1.)?;
    let mut img = image::RgbaImage::default();
    let mut start = 0;
    let mut sum = [0u64; 2];
    let mut allocated = None;
    let mut hashes = std::collections::HashSet::new();
    for i in 0..180 {
        if i == 30 {
            start = counters().0;
        }
        let t = i as f32 / 15.;
        let x = 800. + 140. * (t * 1.2).sin();
        if let Engine::Scene(g, scene) = &mut r.engine {
            let state = State {
                time: t,
                dt: 1. / 15.,
                mouse: [x / 1600., 0.5],
                prev: [0.5 + 0.0875 * ((t - 1. / 15.) * 1.2).sin(), 0.5],
                spectrum: [[0.3 + 0.2 * (t * 2.).sin(); 128]; 2],
                down: false,
            };
            scene.draw(g, &state)?;
            g.finish_frame(&mut img)?;
            let bytes = g
                .pool
                .values()
                .map(|tex| tex.w as u64 * tex.h as u64 * tex.bytes_per_pixel)
                .sum::<u64>();
            if i >= 90 {
                assert_eq!(
                    *allocated.get_or_insert(bytes),
                    bytes,
                    "Texture pool grew after warm-up"
                );
            }
        } else {
            r.tick(t, Some((x as _, 450, false)), &mut img)?;
        }
        if id != "3839711244" {
            assert_eq!(
                img.dimensions(),
                if id == "3148465307" {
                    (2560, 1440)
                } else {
                    (1920, 1080)
                }
            );
        }
        if i >= 30 {
            let (_, ws, priv_bytes) = counters();
            sum[0] += ws as u64;
            sum[1] += priv_bytes as u64;
            hashes.insert(
                img.as_raw()
                    .iter()
                    .step_by(4093)
                    .fold(0u64, |a, &b| a.wrapping_mul(31) + b as u64),
            );
        }
        if i == 179 {
            println!(
                "AUDIT {id} cpu_ms/frame {:.3} ws_MB {:.2} commit_MB {:.2} pool_MB {:.2} unique {}",
                (counters().0 - start) as f64 / 1500000.,
                sum[0] as f64 / 150e6,
                sum[1] as f64 / 150e6,
                allocated.unwrap_or(0) as f64 / 1e6,
                hashes.len()
            );
            for p in img.pixels_mut() {
                p.0.swap(0, 2);
            }
            img.save(format!("target/audit-{id}.png")).map_err(err)?;
        }
    }
    assert!(hashes.len() > 1);
    Ok(())
}

#[test]
#[ignore = "private local comparisons at two playback times"]
fn comparison_samples() -> R<()> {
    for entry in std::fs::read_dir(crate::folders::fixtures().join("Collection")).map_err(err)? {
        let path = entry.map_err(err)?.path();
        let name = path.file_name().unwrap().to_string_lossy();
        let mut r = Renderer::open(&path.join("project.json"), true, 1.)?;
        let mut img = image::RgbaImage::default();
        let mut spectrum = [[0.; 128]; 2];
        let mut track = match &r.engine {
            Engine::Scene(_, scene) if scene.reactive => scene
                .music
                .as_ref()
                .map(audio::TestTrack::open)
                .transpose()?,
            _ => None,
        };
        for i in 0..=200 {
            let time = i as f32 / 15.;
            if let Engine::Scene(g, scene) = &mut r.engine {
                if let Some(source) = &mut track {
                    source.sample(time, &mut spectrum);
                }
                scene.draw(
                    g,
                    &State {
                        time,
                        dt: 1. / 15.,
                        spectrum,
                        ..State::default()
                    },
                )?;
                if i != 82 && i != 200 {
                    continue;
                }
                g.finish_frame(&mut img)?;
            } else {
                r.tick(time, None, &mut img)?;
            }
            if i == 82 || i == 200 {
                let label = if i == 82 { "intro" } else { "scene" };
                println!(
                    "sample {name} {label} bass {:.3} {:.3}",
                    spectrum[0][0], spectrum[1][0]
                );
                let mut rgb = img.clone();
                for p in rgb.pixels_mut() {
                    p.0.swap(0, 2);
                    p[3] = 255;
                }
                rgb.save(format!("target/{label}-{name}.png"))
                    .map_err(err)?;
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "private local source and GPU"]
fn abyss_detail() -> R<()> {
    let dir = &crate::folders::fixtures().join("Collection/3653641024");
    let mut g = Gpu::open()?;
    let mut scene = Scene::open(&mut g, dir)?;
    let mut out = image::RgbaImage::default();
    for (index, time) in [0.0, 2.5, 5.1, 9.8].into_iter().enumerate() {
        scene.draw(
            &mut g,
            &State {
                time,
                dt: 1. / 15.,
                ..Default::default()
            },
        )?;
        g.finish_frame(&mut out)?;
        assert_eq!(out.dimensions(), (1920, 1080));
        // At this time the flat cheek used to have a broad horizontal flash.
        if index == 3 {
            let blue = |y| {
                (935..980)
                    .map(|x| out.get_pixel(x, y)[0] as i32)
                    .sum::<i32>()
                    / 45
            };
            assert!(
                (blue(785) - blue(800)).abs() < 8,
                "Horizontal streak in depth-of-field pass"
            );
            assert!(g.pool.contains_key("ping@4096x2250"));
        }
        for p in out.pixels_mut() {
            p.0.swap(0, 2);
        }
        out.save(format!("target/abyss-{}-{index}.png", g.screen.w))
            .map_err(err)?;
    }
    Ok(())
}

#[cfg(all(test, windows))]
#[test]
#[ignore = "run explicitly with CAERASCAPE_DUAL_SECONDS to measure two active monitors"]
fn two_displays() -> R<()> {
    let Ok(seconds) = std::env::var("CAERASCAPE_DUAL_SECONDS") else {
        return Ok(());
    };
    let seconds = seconds.parse::<u32>().map_err(err)?.clamp(5, 300);
    let workers = ["3148465307", "2846548122"].map(|id| {
        std::thread::spawn(move || -> R<()> {
            let mut r = Renderer::open(
                &crate::folders::fixtures()
                    .join("Collection")
                    .join(id)
                    .join("project.json"),
                true,
                1.,
            )?;
            let mut out = image::RgbaImage::default();
            let begin = std::time::Instant::now();
            let mut rendered = 0;
            let present = |b: &[u8]| {
                assert_eq!(b.len(), 1920 * 1080 * 4);
                std::hint::black_box(b[0]);
                Ok(())
            };
            for i in 0..seconds * 15 {
                std::thread::sleep(
                    std::time::Duration::from_secs_f64(i as f64 / 15.)
                        .saturating_sub(begin.elapsed()),
                );
                if r.tick_to(i as f32 / 15., None, &mut out, Some(&present))? {
                    rendered += 1;
                }
            }
            println!(
                "{id} rendered {rendered} in {:.2}s",
                begin.elapsed().as_secs_f32()
            );
            assert!(rendered >= seconds * 10);
            Ok(())
        })
    });
    for worker in workers {
        worker.join().unwrap()?;
    }
    Ok(())
}

#[test]
#[ignore = "requires OpenGL and CAERASCAPE_TEST_PKG pointing to a Shiokaze package"]
fn packaged_coast_animation() -> R<()> {
    let path = PathBuf::from(std::env::var_os("CAERASCAPE_TEST_PKG").unwrap());
    crate::preferences::CURRENT.with_borrow_mut(|p| {
        p.canvas = (1920, 1080);
        p.texture = std::env::var("CAERASCAPE_TEST_TEXTURE")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        p.post = true;
    });
    let _clip = crate::Clip::read(&path)?;
    let mut render = Renderer::open(&path, true, 1.)?;
    let mut a = image::RgbaImage::default();
    let mut b = image::RgbaImage::default();
    render.tick(0., None, &mut a)?;
    render.tick(1., None, &mut b)?;
    assert_eq!(a.dimensions(), (1920, 1080));
    let mut changed = [0usize; 3];
    for (x, y, p) in a.enumerate_pixels() {
        if p.0[..3]
            .iter()
            .zip(b.get_pixel(x, y).0)
            .any(|(v, w)| v.abs_diff(w) > 8)
        {
            changed[if x < 960 {
                0
            } else if x < 1452 {
                1
            } else {
                2
            }] += 1;
        }
    }
    println!("Significant changes (left, hair and clothing, sea): {changed:?}");
    assert!(changed[1] > 1000 && changed[2] > 100);
    Ok(())
}

#[cfg(all(test, windows))]
pub(crate) fn test_surface(hwnd: *mut std::ffi::c_void) -> R<()> {
    use glow::HasContext;
    use windows_sys::Win32::{Foundation::RECT, Graphics::Gdi::*, UI::WindowsAndMessaging::*};
    let mut r = RECT::default();
    unsafe {
        GetWindowRect(hwnd, &mut r);
    }
    crate::preferences::CURRENT
        .with_borrow_mut(|o| o.canvas = (r.right - r.left, r.bottom - r.top));
    let mut g = Gpu::open()?;
    g.attach(hwnd, &crate::Settings::default(), true)?;
    println!("DirectComposition: {}", g.presenter.is_some());
    for i in 0..2 {
        let mut a = [0.15, 0.4, 0.8];
        let mut b = [0.7, 0.2, 0.3];
        if i == 1 {
            std::mem::swap(&mut a, &mut b);
        }
        g.clear(a);
        unsafe {
            let gl = g.gl();
            gl.enable(glow::SCISSOR_TEST);
            gl.scissor(0, 0, g.screen.w, g.screen.h / 2);
            gl.clear_color(b[0], b[1], b[2], 1.);
            gl.clear(glow::COLOR_BUFFER_BIT);
            gl.disable(glow::SCISSOR_TEST);
        }
        assert!(g.present_gpu());
        std::thread::sleep(std::time::Duration::from_millis(200));
        unsafe {
            let dc = GetDC(std::ptr::null_mut());
            let top = GetPixel(dc, r.left + 5, r.top + 5).to_le_bytes();
            let bottom = GetPixel(dc, r.left + 5, r.bottom - 5).to_le_bytes();
            ReleaseDC(std::ptr::null_mut(), dc);
            println!("top {top:?}, bottom {bottom:?}");
            for (color, expected) in [(top, a), (bottom, b)] {
                for k in 0..3 {
                    assert!((color[k] as f32 - 255. * expected[k]).abs() < 2.);
                }
            }
        }
    }
    Ok(())
}

#[cfg(all(test, windows))]
fn sample(stage: &str) {
    use windows_sys::Win32::System::{ProcessStatus::*, Threading::*};
    unsafe {
        let mut m = PROCESS_MEMORY_COUNTERS_EX::default();
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            (&mut m as *mut PROCESS_MEMORY_COUNTERS_EX).cast(),
            size_of_val(&m) as _,
        );
        println!(
            "{stage} resident {:.2} MB peak {:.2} MB private {:.2} MB",
            m.WorkingSetSize as f64 / 1e6,
            m.PeakWorkingSetSize as f64 / 1e6,
            m.PrivateUsage as f64 / 1e6
        );
    }
}
#[cfg(all(test, windows))]
#[test]
#[ignore = "local Windows scene memory profile, GPU required"]
fn scene_residency() -> R<()> {
    use glow::HasContext;
    let dir = &crate::folders::fixtures().join("Collection/3854448174");
    sample("start");
    let mut g = Gpu::open()?;
    sample("GPU");
    let mut scene = Scene::open(&mut g, dir)?;
    unsafe { g.gl().finish() };
    sample("scene");
    let mut s = State {
        dt: 1. / 15.,
        ..Default::default()
    };
    let frames = std::env::var("CAERASCAPE_PROFILE_FRAMES")
        .ok()
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(600);
    for i in 0..frames {
        s.time = i as f32 * s.dt;
        s.down = i % 90 == 60;
        s.spectrum = [[0.6; 128]; 2];
        scene.draw(&mut g, &s)?;
        unsafe { g.gl().finish() };
        if i % (frames / 10).max(1) == 0 || i + 1 == frames {
            sample(&format!("frame {i}"));
        }
    }
    drop(scene);
    sample("scene dropped");
    drop(g);
    sample("GPU dropped");
    Ok(())
}

#[cfg(all(test, windows))]
#[test]
#[ignore = "private D3D11 collection and shader pack"]
fn d3d_collection() -> R<()> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    let mut failures = vec![];
    let filter = std::env::var("CAERASCAPE_AUDIT_ID").unwrap_or_default();
    let mut entries = std::fs::read_dir(crate::folders::fixtures().join("Collection"))
        .map_err(err)?
        .flatten()
        .map(|e| e.path())
        .collect::<Vec<_>>();
    entries.sort();
    let mut checked = 0;
    for dir in entries {
        let id = dir.file_name().unwrap().to_string_lossy();
        if !filter.is_empty() && !filter.contains(&*id) {
            continue;
        }
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                windows_sys::w!("STATIC"),
                null(),
                WS_POPUP,
                0,
                0,
                1920,
                1080,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            )
        };
        assert!(!hwnd.is_null());
        checked += 1;
        println!("Checking {id}");
        let result = (|| -> R<()> {
            let path = dir.join("project.json");
            let mut r = Renderer::open_backend(&path, true, 1., Some(hwnd))?;
            if !r.d3d() {
                return Err("Missing D3D11 backend".into());
            }
            if let Ok(count) = std::env::var("CAERASCAPE_SOAK") {
                let n = count.parse::<usize>().unwrap();
                let mut img = image::RgbaImage::default();
                let cpu = || unsafe {
                    use windows_sys::Win32::{Foundation::FILETIME, System::Threading::*};
                    let [mut a, mut b, mut k, mut u] = [FILETIME::default(); 4];
                    assert_ne!(
                        GetProcessTimes(GetCurrentProcess(), &mut a, &mut b, &mut k, &mut u),
                        0
                    );
                    let ticks =
                        |t: FILETIME| ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64;
                    (ticks(k) + ticks(u)) as f64 / 1e7
                };
                let mut start = 0.;
                for i in 0..n {
                    if i == 15 {
                        start = cpu();
                    }
                    r.tick_to(
                        i as f32 / 15.,
                        Some((800, 450, i % 90 == 5)),
                        &mut img,
                        Some(&|_| Ok(())),
                    )?;
                    if i + 1 == n
                        && let Ok(wait) = std::env::var("CAERASCAPE_HOLD")
                    {
                        std::thread::sleep(std::time::Duration::from_secs(wait.parse().unwrap()));
                    }
                    if i % 100 == 0 || i + 1 == n {
                        sample(&format!("{i}"));
                    }
                    assert!(img.is_empty());
                }
                if n > 15 {
                    let cores = std::thread::available_parallelism().unwrap().get();
                    println!(
                        "CPU cost per simulated 15 fps second: {:.3}% of {} processors",
                        (cpu() - start) * 1500. / ((n - 15) * cores) as f64,
                        cores
                    );
                }
                return Ok(());
            }
            let mut reference = Renderer::open(&path, true, 1.)?;
            let mut a = image::RgbaImage::default();
            let mut b = image::RgbaImage::default();
            let mut previous = None;
            let mut moving = false;
            for i in 0..6 {
                let t = i as f32 * 0.25;
                let pointer = Some((780 + i * 7, 460, i == 2 && id != "3855712186"));
                if !r.tick(t, pointer, &mut a)? {
                    continue;
                }
                if let Some(first) = &previous {
                    moving |= first != &a;
                } else {
                    previous = Some(a.clone());
                }
                if !reference.tick(t, pointer, &mut b)? {
                    continue;
                }
                if a.dimensions() != b.dimensions() {
                    let (w, h) = b.dimensions();
                    let cw = w.min(h * 16 / 9);
                    let ch = h.min(w * 9 / 16);
                    let crop = image::imageops::crop_imm(&b, (w - cw) / 2, (h - ch) / 2, cw, ch);
                    b = image::imageops::resize(
                        &*crop,
                        a.width(),
                        a.height(),
                        image::imageops::FilterType::Triangle,
                    );
                }
                if a.dimensions() != b.dimensions() {
                    continue;
                }
                let mut sum = 0u64;
                let mut worst = 0;
                for (x, y) in a.iter().zip(b.iter()) {
                    let diff = x.abs_diff(*y);
                    sum += diff as u64;
                    worst = worst.max(diff);
                }
                let mean = sum as f64 / a.len() as f64;
                if id == "3459506773" && mean > 0.1 {
                    return Err(format!("Dark Queen image error {mean}"));
                }
                println!("{id} {i} mean {mean:.4} max {worst}");
                if i == 3 {
                    for (tag, frame) in [("dx", &a), ("gl", &b)] {
                        let mut small = image::imageops::thumbnail(frame, 384, 216);
                        for p in small.pixels_mut() {
                            p.0.swap(0, 2);
                        }
                        small.save(format!("target/{tag}-{id}.png")).map_err(err)?;
                    }
                }
            }
            if !moving {
                return Err("No animation".into());
            }
            drop(reference);
            if let Some(g) = r.desktop_gpu() {
                let count = |g: &Gpu| g.dx.as_ref().unwrap().image_count();
                let live = count(g);
                for _ in 0..3 {
                    g.thumbnail()?;
                    g.release_preview();
                    assert_eq!(count(g), live, "Preview texture retained");
                    g.upload_rgba("test-replace", &[0u8; 64][..], 4, 4)?;
                    g.upload_rgba("test-replace", &[0u8; 64][..], 4, 4)?;
                    assert!(g.upload_rgba("test-replace", &[0u8; 4][..], 4, 4).is_err());
                    g.release_image("test-replace");
                    assert_eq!(count(g), live, "Stale texture retained");
                }
            }
            if id == "3459506773" {
                let saved = crate::preferences::CURRENT.with_borrow(Clone::clone);
                let mut lit = saved.clone();
                lit.aa = true;
                lit.shadow = 2;
                lit.occlusion = 2;
                lit.volume_light = 2;
                lit.soft = true;
                crate::preferences::CURRENT.set(lit);
                {
                    let gpu = r.desktop_gpu().unwrap();
                    gpu.lighting = Some(
                        crate::preferences::CURRENT
                            .with_borrow(|p| lighting::Lighting::new(gpu, p))?,
                    );
                }
                let mut reference = Renderer::open(&path, true, 1.)?;
                r.tick(1.5, None, &mut a)?;
                reference.tick(1.5, None, &mut b)?;
                crate::preferences::CURRENT.set(saved);
                let delta = a
                    .iter()
                    .zip(b.iter())
                    .map(|(&x, &y)| x.abs_diff(y) as u64)
                    .sum::<u64>() as f64
                    / a.len() as f64;
                println!("Lighting and AA mean {delta:.4}");
                if delta > 0.2 {
                    return Err("Lighting mismatch".into());
                }
            }
            if let Engine::Shelf(g, shelf) = &mut r.engine {
                shelf::exercise_controls(g, shelf)?;
            }
            if let Engine::Web(..) = &r.engine {
                for i in 0..165 {
                    r.tick_to(
                        1.5 + i as f32 * 0.15,
                        Some((940, 710, i == 145)),
                        &mut a,
                        Some(&|_| Ok(())),
                    )?;
                }
                if let Engine::Web(_, model) = &r.engine {
                    assert!(model.dialogue_triggered(), "D3D Spine dialogue missing");
                }
            }
            Ok(())
        })();
        unsafe {
            DestroyWindow(hwnd);
        }
        if let Err(e) = result {
            println!("{id} ERROR {e}");
            failures.push((id.into_owned(), e));
        }
    }
    assert!(checked > 0, "No D3D11 projects selected");
    assert!(failures.is_empty(), "{failures:?}");
    Ok(())
}
