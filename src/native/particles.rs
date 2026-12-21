use super::*;
use glam::Vec2;
#[derive(Default)]
struct Emission {
    phase: f64,
    next: u32,
    level: f32,
    last: Option<f32>,
    births: std::collections::VecDeque<(u32, f32)>,
}
impl Emission {
    // Integrate only new births. Retiming existing particles on every beat
    // changes their positions and makes glows jump across the scene.
    fn advance(&mut self, time: f32, rate: f32, level: f32, limit: u32) {
        let prev = self.last.replace(time).unwrap_or(0.);
        let dt = (time - prev).max(0.);
        self.level += (level - self.level) * (dt * 16.).min(1.);
        let speed = (rate * (0.1 + 0.9 * self.level.clamp(0., 1.))) as f64;
        let total = self.phase + speed * dt as f64;
        let n = total.floor() as u32;
        self.phase = total.fract();
        for step in n.saturating_sub(limit)..n {
            if self.births.len() >= limit as usize {
                self.births.pop_front();
            }
            let age = ((n - 1 - step) as f64 + self.phase) / speed;
            self.births
                .push_back((self.next.wrapping_add(step), time - age as f32));
        }
        self.next = self.next.wrapping_add(n);
    }
}
#[test]
fn beat_does_not_retime_existing_sparks() {
    let mut e = Emission::default();
    e.advance(3., 10., 0., 30);
    let first = e.births[0];
    assert_eq!(e.births.len(), 3);
    e.advance(3.5, 10., 1., 30);
    assert_eq!(e.births.len(), 8);
    assert_eq!(e.births[0], first);
    e.advance(3000., 10., 1., 30);
    assert_eq!(e.births.len(), 30);
}
pub struct System {
    emission: Emission,
    texture: Tex,
    add: u8,
    overbright: f32,
    config: V,
    independent: Option<Box<System>>,
    child: Option<Tex>,
    refraction: Option<(Shader, Tex)>,
}
fn find<'a>(v: &'a V, k: &str) -> &'a V {
    arr(v).iter().find(|p| p["name"] == k).unwrap_or(&V::Null)
}
fn mix(a: f32, b: f32, f: f32) -> f32 {
    a + (b - a) * f
}
fn xy(v: &V, default: f32) -> Vec2 {
    let [x, y, _] = vec3(v, default);
    Vec2::new(x, y)
}
impl System {
    pub fn new(g: &mut Gpu, dir: &Path, d: &V, p: &V) -> R<Self> {
        let mat = |a: &V| &d[string(&a["material"])]["passes"][0];
        let m = mat(p);
        let key = string(&m["textures"][0]);
        let texture = fx::load(g, dir, d, key)?;
        let child_name = string(&p["children"][0]["name"]);
        // Independent children own their emitters, tint, lifetime and fades.
        // Only event-follow effects should be duplicated on each parent sprite.
        let independent = if !child_name.is_empty()
            && p["children"][0]["type"].is_null()
            && !d[child_name].is_null()
            && d[child_name]["children"][0].is_null()
        {
            Some(Box::new(Self::new(g, dir, d, &d[child_name])?))
        } else {
            None
        };
        let child = if independent.is_none()
            && !child_name.is_empty()
            && !d[child_name].is_null()
            && !key.starts_with("particle/fire/")
        {
            Some(fx::load(
                g,
                dir,
                d,
                string(&mat(&d[child_name])["textures"][0]),
            )?)
        } else {
            None
        };
        let refraction = if m["combos"]["REFRACT"] == 1 {
            let normal = fx::load_normal(g, dir, d, m["textures"][1].as_str().unwrap_or(key))?;
            let fragment = "#version 330 core\nin vec2 uv;out vec4 pixel;uniform sampler2D g_Texture0;uniform sampler2D g_Texture1;uniform vec4 tint;
 void main(){vec2 p=gl_FragCoord.xy/vec2(textureSize(g_Texture0,0));vec4 n=texture(g_Texture1,uv);vec2 delta=n.rg*2.-1.;float a=smoothstep(.03,.55,length(delta))*n.a;vec2 q=p+delta*vec2(.006,.01);pixel=vec4(texture(g_Texture0,q).rgb+0.06*max(0.,delta.y),a*tint.a);}";
            let single = || {
                g.shader("#version 330 core\nin vec2 a_Position;in vec2 a_TexCoord;out vec2 uv;void main(){gl_Position=vec4(a_Position,0,1);uv=a_TexCoord;}", fragment)
            };
            #[cfg(windows)]
            let shader = if child.is_none()
                && (g.dx.is_some()
                    || cfg!(test) && std::env::var_os("CAERASCAPE_EXPORT_GLSL").is_some())
            {
                // Preserve each droplet's opacity in the vertex data. The
                // background is captured once before drawing the whole system.
                let batch = fragment
                    .replace("uniform vec4 tint;", "in vec4 color;")
                    .replace("tint.a", "color.a");
                let batched = g.shader(gpu::BLIT_V, &batch)?;
                if g.dx.is_some() { batched } else { single()? }
            } else {
                single()?
            };
            #[cfg(not(windows))]
            let shader = single()?;
            Some((shader, normal))
        } else {
            None
        };
        Ok(Self {
            emission: Emission::default(),
            texture,
            overbright: num(
                &m["constantshadervalues"]["ui_editor_properties_overbright"],
                1.,
            ),
            refraction,
            add: if m["blending"] == "additive" { 2 } else { 1 },
            config: p.clone(),
            independent,
            child,
        })
    }
    pub fn draw(&mut self, g: &mut Gpu, o: &V, tr: Transform, s: &State) -> R<()> {
        let capture = if self.refraction.is_some() {
            Some(g.capture()?)
        } else {
            None
        };
        let p = &self.config;
        let a = &p["initializer"];
        let op = &p["operator"];
        let ov = &o["instanceoverride"];
        let movement = find(op, "movement");
        let fade = find(op, "alphafade");
        let osc = find(op, "oscillateposition");
        let vel = find(a, "velocityrandom");
        let min = xy(&vel["min"], 0.);
        let max = if vel["max"].is_null() {
            min
        } else {
            xy(&vel["max"], 0.)
        };
        let gravity = xy(&movement["gravity"], 0.);
        let drag = num(&movement["drag"], 0.);
        let mask = xy(&osc["mask"], 1.);
        let mut color = vec3(&ov["colorn"], 1.);
        if ov["colorn"].is_null() {
            let c = find(a, "colorrandom");
            if !c["min"].is_null() {
                color = vec3(&c["min"], 255.).map(|n| n / 255.)
            }
        }
        let random_color = find(a, "colorrandom");
        let color_end = if ov["colorn"].is_null() && !random_color["max"].is_null() {
            vec3(&random_color["max"], 255.).map(|n| n / 255.)
        } else {
            color
        };
        let limit = (num(&p["maxcount"], 64.) * num(&ov["count"], 1.)).clamp(0., 4096.) as u32;
        let distribution = |key: &str, def: f32| {
            let v = find(a, key);
            let lo = num(&v["min"], def);
            let hi = num(&v["max"], lo);
            let exp = v["exponent"].as_f64().map(|x| x as f32);
            move |r: f32| mix(lo, hi, exp.map_or(r, |power| r.powf(power)))
        };
        let life_sample = distribution("lifetimerandom", 3.);
        let size_sample = distribution("sizerandom", 12.);
        let alpha_sample = distribution("alpharandom", 1.);
        let lifetime = num(&ov["lifetime"], 1.);
        let source_seed = (num(&o["id"], 0.) as u32).wrapping_mul(1999);
        let velocity_scale = num(&ov["speed"], 1.);
        let alpha_scale = tr.alpha * num(&ov["alpha"], 1.);
        let fade_in = num(&fade["fadeintime"], 0.15).max(0.001);
        let fade_out = (1. - num(&fade["fadeouttime"], 0.75)).max(0.001);
        let scale = num(&ov["size"], 1.);
        let renderer = &p["renderer"][0];
        let streak = matches!(string(&renderer["name"]), "spritetrail" | "ropetrail");
        let changes: Vec<_> = arr(op)
            .iter()
            .filter(|v| v["name"] == "sizechange")
            .collect();
        let z = |v: &V, def: f32| {
            if val(v).is_number() {
                num(v, def)
            } else {
                vec3(v, def)[2]
            }
        };
        let angular = z(&find(op, "angularmovement")["force"], 0.);
        let rotation_range = |v: &V, default: f32| (z(&v["min"], 0.), z(&v["max"], default));
        let (base_min, base_max) = rotation_range(
            find(a, "rotationrandom"),
            if find(a, "rotationrandom").is_null() {
                0.
            } else {
                std::f32::consts::TAU
            },
        );
        let (spin_min, spin_max) = rotation_range(find(a, "angularvelocityrandom"), 0.);
        let basis = tr.mat.matrix2;
        let system_angle = basis.x_axis.to_angle();
        let system_size = basis.x_axis.length();
        let aspect = basis.y_axis.length() / basis.x_axis.length().max(0.0001);
        let shade = find(op, "colorchange");
        let shade_start = vec3(&shade["startvalue"], 1.);
        let shade_end = vec3(&shade["endvalue"], 1.);
        let wind = find(op, "turbulence");
        let drift = find(a, "turbulentvelocityrandom");
        let blink = find(op, "oscillatealpha");
        let remap = find(op, "remapvalue");
        let attract = find(op, "controlpointattract");
        let responsive = string(&ov["rate"]["script"]).contains("audioBuffer");
        let range = |v: &V, k: &str, lo: f32, hi: f32| {
            let min = num(&v[format!("{k}min")], lo);
            let max = num(&v[format!("{k}max")], hi);
            move |r| mix(min, max, r)
        };
        let drift_speed = range(drift, "speed", 0., 100.);
        let wind_speed = range(wind, "speed", 1., 15.);
        let blink_freq = range(blink, "frequency", 1., 10.);
        let blink_scale = range(blink, "scale", 0., 1.);
        let wind_mask = xy(&wind["mask"], 1.);
        let cp = arr(&p["controlpoint"])
            .iter()
            .find(|c| c["id"] == attract["controlpoint"]);
        let mut target = xy(&attract["origin"], 0.);
        if let Some(cp) = cp {
            target += xy(&cp["offset"], 0.);
            if cp["flags"].as_u64().unwrap_or(0) & 1 != 0 && basis.determinant().abs() > 1e-6 {
                target += tr
                    .mat
                    .inverse()
                    .transform_point2(Vec2::from_array(s.mouse) * Vec2::new(3840., 2160.));
            }
        }
        #[cfg(windows)]
        let refracted = if self.child.is_none() {
            self.refraction.as_ref().and_then(|(shader, normal)| {
                Some((g.dx.as_ref()?, shader.dx.as_ref()?, [capture?, *normal]))
            })
        } else {
            None
        };
        #[cfg(windows)]
        let is_batched = refracted.is_some();
        #[cfg(not(windows))]
        let is_batched = false;
        let flush = |vertices: &[[f32; 8]]| {
            if vertices.is_empty() {
                return;
            }
            #[cfg(windows)]
            if let Some((dx, prog, inputs)) = refracted {
                dx.draw(
                    prog,
                    &inputs,
                    Some(g.screen),
                    g.screen,
                    &[],
                    &[],
                    Some(vertices),
                    1,
                    [1.; 4],
                    None,
                );
                return;
            }
            g.sprites(self.texture, vertices, self.add);
        };
        let mut batch = [[0.; 8]; 6 * 64];
        let mut used = 0;
        let tex = self.texture;
        let ratio = if tex.atlas.cols > 0 {
            1.
        } else {
            tex.w as f32 / tex.h as f32
        };
        let sequence = num(&p["sequencemultiplier"], 1.);
        let random_frame = p["animationmode"] == "randomframe";
        let flame = string(&p["material"]).ends_with("/torch.json");
        for em in arr(&p["emitter"]) {
            let rate = num(&em["rate"], 1.) * num(&ov["rate"], 1.);
            if rate <= 0. {
                continue;
            }
            let time = s.time + num(&p["starttime"], 3.);
            let last = (time * rate).floor() as u32;
            let start = last.saturating_add(1).saturating_sub(limit);
            let count = if responsive {
                self.emission.advance(time, rate, s.band(0, 16), limit);
                self.emission.births.len() as u32
            } else {
                last.saturating_add(1) - start
            };
            let pos = xy(&em["origin"], 0.);
            let dir = xy(&em["directions"], 1.);
            let ext = xy(&em["distancemax"], 0.);
            for offset in 0..count {
                let (i, born) = if responsive {
                    self.emission.births[offset as usize]
                } else {
                    (start + offset, (start + offset) as f32 / rate)
                };
                let seed = i.wrapping_mul(97).wrapping_add(source_seed);
                let r = |k: u32| random(seed.wrapping_add(k));
                let age = time - born;
                let life = life_sample(r(0)) * lifetime;
                if age < 0. || age >= life {
                    continue;
                }
                let f = age / life;
                let spawn = if em["name"] == "sphererandom" {
                    Vec2::from_angle(r(1) * std::f32::consts::TAU)
                        * mix(
                            num(&em["distancemin"], 0.),
                            num(&em["distancemax"], 0.),
                            r(2).sqrt(),
                        )
                        * dir
                } else {
                    Vec2::new(2. * r(1) - 1., 2. * r(2) - 1.) * ext
                };
                let mut speed =
                    Vec2::new(mix(min.x, max.x, r(3)), mix(min.y, max.y, r(4))) * velocity_scale;
                if !drift.is_null() {
                    let phi =
                        r(20) * std::f32::consts::TAU + num(&drift["timescale"], 0.) * (time - age);
                    let direction = if flame {
                        // Keep turbulence rising along the torch's local axis.
                        Vec2::from_angle(std::f32::consts::FRAC_PI_2 + phi.sin() * 0.42) * 0.54
                    } else {
                        Vec2::from_angle(phi)
                    };
                    speed += direction * drift_speed(r(19));
                }
                if remap["output"] == "velocity" {
                    let k = 0.5
                        + 0.5
                            * ((time - age) * num(&remap["transforminputscale"], 1.) + r(19) * 6.)
                                .sin();
                    speed =
                        xy(&remap["outputrangemin"], 0.).lerp(xy(&remap["outputrangemax"], 0.), k)
                }
                let mut displacement = if drag > 0.001 {
                    let dt = (1. - (-drag * age).exp()) / drag;
                    speed * dt + gravity * ((age - dt) / drag)
                } else {
                    speed * age + gravity * (0.5 * age * age)
                };
                if !wind.is_null() {
                    let frequency = wind_speed(r(21));
                    let phase = r(22) * num(&wind["phasemax"], 6.);
                    let omega = (num(&wind["scale"], 0.01) * frequency * 6.).max(0.01);
                    displacement += wind_mask
                        * ((phase.cos() - (phase + age * omega).cos()) * frequency / omega)
                }
                if !attract.is_null() {
                    let delta = target - spawn - displacement;
                    let radius = delta.length().max(num(&attract["threshold"], 1.));
                    displacement += delta.normalize_or_zero()
                        * (num(&attract["scale"], 0.) * age * age / (2. * radius));
                }
                let offset = if osc.is_null() {
                    Vec2::ZERO
                } else {
                    let phase =
                        age * mix(
                            num(&osc["frequencymin"], 0.),
                            num(&osc["frequencymax"], 1.),
                            r(6),
                        ) + r(7) * 6.2831855;
                    mask * phase.sin()
                        * mix(num(&osc["scalemin"], 0.), num(&osc["scalemax"], 0.), r(8))
                };
                let point = tr.mat.transform_point2(pos + spawn + displacement + offset);
                let mut alpha = alpha_scale * alpha_sample(r(11));
                if !fade.is_null() {
                    alpha *= (f / fade_in).min(1.) * ((1. - f) / fade_out).min(1.)
                }
                let fraction = |v: &V| {
                    let from = num(&v["starttime"], 0.);
                    let to = num(&v["endtime"], 1.);
                    ((f - from) / (to - from).max(0.001)).clamp(0., 1.)
                };
                if !blink.is_null() {
                    let wave = 0.5 + 0.5 * (age * blink_freq(r(23)) + r(24) * 6.).sin();
                    alpha *= blink_scale(wave)
                }
                if alpha <= 0.001 {
                    continue;
                }
                let size = size_sample(r(9))
                    * scale
                    * system_size
                    * changes
                        .iter()
                        .map(|change| {
                            mix(
                                num(&change["startvalue"], 1.),
                                num(&change["endvalue"], 0.),
                                fraction(change),
                            )
                        })
                        .product::<f32>();
                if size <= 0.
                    || point.x < -size * 2.
                    || point.y < -size * 2.
                    || point.x > 3840. + size * 2.
                    || point.y > 2160. + size * 2.
                {
                    continue;
                }
                let mut color: [f32; 3] =
                    std::array::from_fn(|k| mix(color[k], color_end[k], r(25)));
                if !shade.is_null() {
                    let t = fraction(shade);
                    for k in 0..3 {
                        color[k] *= mix(shade_start[k], shade_end[k], t);
                    }
                }
                let rot = if streak {
                    tr.mat.transform_vector2(speed + gravity * age).to_angle()
                } else {
                    system_angle
                        + mix(base_min, base_max, r(10))
                        + age * mix(spin_min, spin_max, r(12))
                        + 0.5 * angular * age * age
                };
                let c = [
                    color[0] * self.overbright,
                    color[1] * self.overbright,
                    color[2] * self.overbright,
                    alpha.clamp(0., 1.),
                ];
                let w = if streak {
                    let lo = num(&renderer["minlength"], 0.).max(0.);
                    let hi = num(&renderer["maxlength"], f32::MAX).max(lo);
                    size + system_size
                        * ((speed + gravity * age).length() * num(&renderer["length"], 0.1))
                            .clamp(lo, hi)
                } else {
                    size
                };
                if let Some(glow) = self.child {
                    g.paint(
                        glow,
                        &quad(point.x, point.y, size * 2., size * 2., rot),
                        &[],
                        c,
                        2,
                    )
                }
                let mut vertices = if streak {
                    quad(point.x, point.y, w, size * aspect * ratio.min(1.), rot)
                } else if (aspect - 1.).abs() > 0.0001 {
                    // Apply the emitter's non-uniform stretch AFTER local rotation.
                    // Otherwise spinning light shafts swing across the whole image.
                    let local = glam::Mat2::from_angle(rot - system_angle);
                    let axes = basis * local * (w / basis.x_axis.length().max(0.0001));
                    QUAD.map(|[x, y, u, v]| {
                        let corner = point
                            + axes * Vec2::new(x * 0.5 * ratio.min(1.), -y * 0.5 / ratio.max(1.));
                        [corner.x / 1920. - 1., corner.y / 1080. - 1., u, v]
                    })
                } else {
                    quad(
                        point.x,
                        point.y,
                        w * ratio.min(1.),
                        size / ratio.max(1.),
                        rot,
                    )
                };
                let atlas = self.texture.atlas;
                let phase = if random_frame { r(15) } else { f * sequence };
                atlas.map(&mut vertices, phase, self.texture);
                if let (Some((shader, normal)), Some(background)) = (&self.refraction, capture) {
                    if atlas.cols == 0 && p["animationmode"] == "randomframe" && normal.w > normal.h
                    {
                        let count = (normal.w / normal.h) as f32;
                        for v in &mut vertices {
                            v[2] = (v[2] + (r(15) * count).floor()) / count;
                        }
                    }
                    if !is_batched {
                        g.draw(
                            shader,
                            &[background, *normal],
                            g.screen,
                            &vertices,
                            &[],
                            1,
                            c,
                            None,
                        );
                        continue;
                    }
                } else if self.child.is_some() {
                    g.paint(self.texture, &vertices, &[], c, self.add);
                    continue;
                }
                {
                    for j in [0, 1, 2, 2, 1, 3] {
                        let [x, y, u, v] = vertices[j];
                        batch[used] = [x, y, u, v, c[0], c[1], c[2], c[3]];
                        used += 1;
                    }
                    if used == batch.len() {
                        flush(&batch);
                        used = 0;
                    }
                }
            }
        }
        flush(&batch[..used]);
        if let Some(system) = &mut self.independent {
            system.draw(g, o, tr, s)?;
        }
        Ok(())
    }
}
