use super::*;
use rusty_spine::{
    AnimationEvent, AnimationStateData, Atlas, BlendMode, Physics, SkeletonBinary,
    controller::SkeletonController,
};
use std::sync::{Arc, Mutex, Once};
pub struct Model {
    controller: SkeletonController,
    #[cfg(test)]
    spoken: Arc<std::sync::atomic::AtomicBool>,
    pages: [Tex; 2],
    voice: usize,
    busy: f32,
    mode: u8,
    down: bool,
    touch: [f32; 2],
    origin: [[f32; 2]; 2],
    pub cues: Arc<Mutex<Vec<String>>>,
    idle: f32,
}
fn asset(p: &Path, hash: u64) -> R<Vec<u8>> {
    let b = std::fs::read(p).map_err(err)?;
    if b.iter().fold(14695981039346656037u64, |a, &v| {
        (a ^ v as u64).wrapping_mul(1099511628211)
    }) != hash
    {
        return Err("Unsupported Spine project revision".into());
    }
    Ok(b)
}
impl Model {
    pub fn open(g: &mut Gpu, dir: &Path) -> R<Self> {
        static CALLBACKS: Once = Once::new();
        CALLBACKS.call_once(|| {
            rusty_spine::extension::set_create_texture_cb(|page, name| {
                page.renderer_object()
                    .set(usize::from(name.ends_with("_2.png")))
            });
            rusty_spine::extension::set_dispose_texture_cb(|page| unsafe {
                page.renderer_object().dispose::<usize>();
            });
        });
        let root = dir.join("assets/4k");
        let atlas = Arc::new(
            Atlas::new(
                &asset(&root.join("CH0295_home.atlas"), 11417704610346022929)?,
                "",
            )
            .map_err(err)?,
        );
        let data = Arc::new(
            SkeletonBinary::new(atlas)
                .read_skeleton_data(&asset(
                    &root.join("CH0295_home.skel"),
                    14402887175936378814,
                )?)
                .map_err(err)?,
        );
        let state = Arc::new(AnimationStateData::new(data.clone()));
        let mut ctrl = SkeletonController::new(data, state);
        let cues = Arc::new(Mutex::new(Vec::new()));
        let queue = cues.clone();
        let spoken = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let fired = spoken.clone();
        ctrl.animation_state.set_listener(move |_, event| {
            if let AnimationEvent::Event { name, string, .. } = event
                && name == "Talk"
            {
                fired.store(true, std::sync::atomic::Ordering::Relaxed);
                queue.lock().unwrap().push(string.to_string());
            }
        });
        let intro = crate::preferences::CURRENT.with_borrow(|p| p.props["introanimation"] != false);
        let busy = if intro {
            ctrl.animation_state
                .set_animation_by_name(0, "Start_Idle_01", false)
                .map_err(err)?
                .animation_end()
        } else {
            0.
        };
        ctrl.animation_state
            .add_animation_by_name(0, "Idle_01", true, 0.)
            .map_err(err)?;
        let origin = ["Touch_Point", "Touch_Eye"].map(|key| {
            ctrl.skeleton
                .find_bone(key)
                .map_or([0.; 2], |b| [b.x(), b.y()])
        });
        let mut page = |name: &str| {
            g.image(
                name,
                &image::open(root.join(name)).map_err(err)?.into_rgba8(),
                false,
            )
        };
        let pages = [page("CH0295_home.png")?, page("CH0295_home_2.png")?];
        Ok(Self {
            controller: ctrl,
            #[cfg(test)]
            spoken,
            pages,
            voice: 1,
            busy,
            mode: 0,
            down: false,
            touch: [0.; 2],
            origin,
            cues,
            idle: busy + 17.,
        })
    }
    #[cfg(test)]
    pub fn dialogue_triggered(&self) -> bool {
        self.spoken.load(std::sync::atomic::Ordering::Relaxed)
    }
    pub fn draw(&mut self, g: &Gpu, s: &State) -> R<()> {
        let a = &mut self.controller.animation_state;
        let (zoom, dx, dy, idle, pat, look) = crate::preferences::CURRENT.with_borrow(|p| {
            let v = &p.props;
            (
                num(&v["scale"], 0.8).clamp(0.1, 2.) / 0.8,
                num(&v["positionx"], 0.) / 50.,
                -num(&v["positiony"], 0.) / 50.,
                v["idleanimation"] != false,
                v["headpatting"] != false,
                v["mousetracking"] != false,
            )
        });
        let x = ((s.mouse[0] * 2. - 1. - dx) / zoom + 1.) * 1600. - 320.;
        let y = ((s.mouse[1] * 2. - 1. + dy) / zoom + 1.) * 900. - 100.;
        if s.down && !self.down && s.time >= self.busy {
            self.touch = [x, y];
            self.mode = if pat && (1440.0..2050.).contains(&x) && (300.0..670.).contains(&y) {
                1
            } else if (1300.0..1900.).contains(&x) && (1140.0..1600.).contains(&y) {
                2
            } else {
                if look { 3 } else { 0 }
            };
            if self.mode == 1 {
                a.set_animation_by_name(1, "Pat_01_M", false).map_err(err)?;
            }
            if self.mode == 3 {
                a.set_animation_by_name(1, "Look_01_M", false)
                    .map_err(err)?;
                let _ = a.set_animation_by_name(2, "Look_01_A", false);
            }
        }
        if !s.down && self.down {
            if self.mode == 2 {
                for (track, suffix) in [(1, "M"), (2, "A")] {
                    let len = a
                        .set_animation_by_name(
                            track,
                            &format!("Talk_0{}_{suffix}", self.voice),
                            false,
                        )
                        .map_err(err)?
                        .animation_end();
                    a.add_empty_animation(track, 0.5, len);
                    self.busy = self.busy.max(s.time + len);
                }
                self.voice = self.voice % 5 + 1;
            } else if self.mode != 0 {
                a.set_empty_animation(1, 0.25);
                a.set_empty_animation(2, 0.25);
            }
            self.mode = 0;
        }
        self.down = s.down;
        if idle && s.time > self.idle && s.time >= self.busy && self.mode == 0 {
            if a.set_animation_by_name(0, "Idle_01_R", false).is_ok() {
                a.add_animation_by_name(0, "Idle_01", true, 0.)
                    .map_err(err)?;
            }
            self.idle = s.time + 23.;
        }
        for (i, name) in ["Touch_Point", "Touch_Eye"].iter().enumerate() {
            let mut delta = [0., 0.];
            if i == 0 && self.mode == 1 {
                delta = [
                    ((x - self.touch[0]) * 0.35).clamp(-30., 30.),
                    ((self.touch[1] - y) * 0.35).clamp(-30., 30.),
                ]
            }
            if i == 1 && self.mode == 3 {
                delta = [
                    ((x - 1280.) * 0.12).clamp(-100., 100.),
                    ((800. - y) * 0.12).clamp(-56., 56.),
                ]
            }
            if let Some(mut bone) = self.controller.skeleton.find_bone_mut(name) {
                let k = 1. - (-s.dt / 0.055).exp();
                let bx = bone.x();
                let by = bone.y();
                bone.set_x(bx + (self.origin[i][0] + delta[0] - bx) * k);
                bone.set_y(by + (self.origin[i][1] + delta[1] - by) * k);
            }
        }
        self.controller.update(s.dt, Physics::Update);
        g.clear([0.; 3]);
        let parts = self.controller.renderables();
        let n = parts.len().max(1) as f32;
        for (i, part) in parts.into_iter().enumerate() {
            let Some(ptr) = part.attachment_renderer_object else {
                continue;
            };
            // Every page has a usize installed by our texture callback above.
            let t = self.pages[unsafe { *ptr.cast::<usize>() }];
            let verts = part
                .vertices
                .iter()
                .zip(part.uvs)
                .map(|(p, uv)| {
                    [
                        p[0] / 1600. * zoom + dx,
                        (p[1] - 900.) / 900. * zoom + dy,
                        uv[0],
                        uv[1],
                    ]
                })
                .collect::<Vec<_>>();
            let mut c = part.color;
            if part.blend_mode == BlendMode::Additive
                && self
                    .controller
                    .skeleton
                    .slot_at_index(part.slot_index)
                    .is_some_and(|slot| {
                        matches!(
                            slot.data().name(),
                            "FX_SunFlare_01" | "FX_SunFlare_02" | "TopLight"
                        )
                    })
            {
                c.a *= 0.4;
            }
            let blend = match part.blend_mode {
                BlendMode::Additive => 2,
                BlendMode::Multiply => 3,
                BlendMode::Screen => 4,
                _ => 1,
            };
            if blend == 1
                && let Some(l) = &g.lighting
            {
                l.layer(
                    g,
                    t,
                    &verts,
                    &part.indices,
                    c.a,
                    0.08 + 0.78 * (i + 1) as f32 / n,
                    true,
                );
            }
            g.paint(t, &verts, &part.indices, [c.r, c.g, c.b, c.a], blend)
        }
        Ok(())
    }
}
