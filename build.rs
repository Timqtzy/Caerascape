use gif::{Encoder, Frame, Repeat};
use std::{f32::consts::TAU, fs::File, path::PathBuf};
const W: usize = 640;
const H: usize = 360;
fn hash(mut n: u32) -> f32 {
    n = n.wrapping_mul(2654435761);
    n ^= n >> 16;
    n = n.wrapping_mul(2246822519);
    n as f32 / u32::MAX as f32
}
// Compile the fixed sprite shaders on the build host. No compiler DLL is
// needed by the background renderer. Cross-builds can still use OpenGL.
#[cfg(windows)]
fn sprite_shaders(out: &std::path::Path) {
    use windows::{Win32::Graphics::Direct3D::Fxc::*, core::s};
    let source = include_bytes!("src/native/sprite.hlsl");
    for (entry, profile, file) in [
        (s!("vs"), s!("vs_4_0"), "sprite-vs.bin"),
        (s!("ps"), s!("ps_4_0"), "sprite-ps.bin"),
    ] {
        unsafe {
            let mut code = None;
            D3DCompile(
                source.as_ptr().cast(),
                source.len(),
                None,
                None,
                None,
                entry,
                profile,
                D3DCOMPILE_OPTIMIZATION_LEVEL3,
                0,
                &mut code,
                None,
            )
            .expect("compile sprite shader");
            let code = code.unwrap();
            let bytes = std::slice::from_raw_parts(
                code.GetBufferPointer().cast::<u8>(),
                code.GetBufferSize(),
            );
            std::fs::write(out.join(file), bytes).unwrap();
        }
    }
}

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
        println!("cargo:rerun-if-env-changed=CAERASCAPE_DX_PACK");
        let mut code = String::from("fn packed(key:&str)->Option<&'static [u8]>{ match key {");
        if let Some(dir) = std::env::var_os("CAERASCAPE_DX_PACK") {
            let dir = std::fs::canonicalize(dir).unwrap();
            println!("cargo:rerun-if-changed={}", dir.display());
            for item in std::fs::read_dir(dir).unwrap() {
                let path = item.unwrap().path();
                if path.extension().is_some_and(|e| e == "bin") {
                    code.push_str(&format!(
                        "{:?}=>Some(include_bytes!({:?})),",
                        path.file_stem().unwrap(),
                        path
                    ));
                }
            }
        }
        code.push_str("_=>None}}");
        std::fs::write(out.join("dx_pack.rs"), code).unwrap();
        println!("cargo:rerun-if-changed=src/native/sprite.hlsl");
        #[cfg(windows)]
        sprite_shaders(&out);
        #[cfg(not(windows))]
        for file in ["sprite-vs.bin", "sprite-ps.bin"] {
            std::fs::write(out.join(file), []).unwrap();
        }
    }
    if std::env::var("TARGET").is_ok_and(|t| t.ends_with("windows-msvc")) {
        // Layered child windows require a Windows 8+ compatibility declaration.
        println!("cargo:rerun-if-changed=caerascape.manifest");
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg=/MANIFESTINPUT:caerascape.manifest");
    }
    println!("cargo:rerun-if-changed=build.rs");
    for (i, colors) in [
        [0x130f39, 0x994b98, 0xff996c, 0xfff7af],
        [0x041832, 0x087888, 0x80f7d2, 0xe4fff0],
        [0x450e33, 0xe24352, 0xffaf52, 0xfff1ba],
        [0x080c2f, 0x3748ad, 0xb299ff, 0xffe9ff],
        [0x092330, 0x386c85, 0xf5baaa, 0xffeed2],
        [0x211239, 0xa33086, 0xff72ae, 0xffeaef],
    ]
    .into_iter()
    .enumerate()
    {
        let mut pal = vec![];
        for j in 0..256 {
            let k = (j / 85).min(2);
            for shift in [16, 8, 0] {
                let c = |a: usize| ((colors[a] >> shift) & 255) as f32;
                pal.push((c(k) + (c(k + 1) - c(k)) * (j - k * 85) as f32 / 85.) as u8);
            }
        }
        let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join(format!("{i}.gif"));
        let mut enc = Encoder::new(File::create(out).unwrap(), W as _, H as _, &pal).unwrap();
        enc.set_repeat(Repeat::Infinite).unwrap();
        let mut sky = vec![0u8; W * H];
        let sun = [390., 240., 330., 430., 180., 315.][i];
        let sy = [147., 103., 174., 95., 138., 123.][i];
        let radius = [58., 32., 84., 39., 45., 68.][i];
        for x in 0..W {
            let u = x as f32;
            let ridge = |l: usize| {
                let mut v = 0.;
                for (n, s) in [91., 38., 15., 6., 2.].into_iter().enumerate() {
                    let t = u / s;
                    let f = |b| hash(b + 10000 * (l + i * 5) as u32 + 700 * n as u32);
                    v += s * 0.81 * (f(t as u32) * (1. - t.fract()) + f(t as u32 + 1) * t.fract());
                }
                227. + l as f32 * 15. - v * (0.35 + (u - sun).abs() / 280.)
            };
            let hills = [ridge(0), ridge(1), ridge(2)];
            for y in 0..233 {
                let v = y as f32;
                let d = (u - sun).hypot(v - sy);
                let mut a = 8. + v * 0.73 + 55. * (-d / 105.).exp();
                if hash((y * W + x + i * W * H) as u32) > 0.998 && y < 135 {
                    a = 213.;
                }
                if d < radius && !(i == 2 && y > 163 && y % 11 < 4) {
                    a = 254. - (v - sy + radius) * 0.22;
                }
                for (l, h) in hills.iter().enumerate() {
                    if v > *h {
                        a = 66. - 29. * l as f32 + (v - h) * 0.16;
                    }
                }
                sky[y * W + x] = a as u8;
            }
        }
        for t in 0..48 {
            let mut pixels = sky.clone();
            let phase = TAU * t as f32 / 48.;
            for y in 233..H {
                let z = (y - 233) as f32;
                let r = hash(y as u32);
                let wave = (phase + r * TAU).sin();
                let ry = 232 - (z * 0.84 + wave * (1. + z * 0.06)) as usize;
                for x in 0..W {
                    let dx = x as f32 - sun;
                    let rx = (x as f32 + wave * (3. + z * 0.13)).clamp(0., 639.) as usize;
                    let mut a = sky[ry * W + rx] as f32 * (0.83 - z * 0.003) + r * 16.;
                    if dx.abs() < (radius * 0.68 + z * 0.18) * (0.5 + wave * 0.48) && r > 0.64 {
                        a = 235. - z * 0.6;
                    }
                    pixels[y * W + x] = a as u8;
                }
            }
            for n in 0..46 {
                let x = (hash(n) * 640. + phase.sin() * 5.).rem_euclid(639.) as usize;
                let y = (hash(n + 71) * 232. - phase * 232. / TAU).rem_euclid(232.) as usize;
                pixels[y * W + x] = 248;
            }
            let frame = Frame {
                width: W as _,
                height: H as _,
                delay: 8,
                buffer: pixels.into(),
                ..Default::default()
            };
            enc.write_frame(&frame).unwrap();
        }
    }
}
