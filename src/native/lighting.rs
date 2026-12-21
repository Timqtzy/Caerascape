use super::*;
use crate::preferences::Options;

const VERT: &str = "#version 330 core
in vec2 a_Position;in vec2 a_TexCoord;out vec2 uv;
void main(){gl_Position=vec4(a_Position,0.,1.);uv=a_TexCoord;}";
const MASK: &str = "#version 330 core
uniform sampler2D g_Texture0;uniform vec4 tint;in vec2 uv;out vec4 pixel;
void main(){pixel=vec4(tint.rgb,texture(g_Texture0,uv).a*tint.a);}";
const AA: &str = "#version 330 core
uniform sampler2D g_Texture0;
in vec2 uv;out vec4 pixel;
#define px (1./vec2(textureSize(g_Texture0,0)))
float luma(vec2 d){return dot(texture(g_Texture0,uv+px*d).rgb,vec3(.299,.587,.114));}
void main(){
 float a=luma(vec2(-1.,-1.)), b=luma(vec2(1.,-1.)), c=luma(vec2(-1.,1.)),d=luma(vec2(1.,1.));
 vec4 center=texture(g_Texture0,uv);
 float lo=min(min(a,b),min(c,d)), hi=max(max(a,b),max(c,d));
 if(hi-lo<max(.035,hi*.10)){pixel=center;return;}
 vec2 dir=vec2(c+d-a-b,a+c-b-d);
 dir=clamp(dir/(min(abs(dir.x),abs(dir.y))+max(.01,(a+b+c+d)*.03125)),vec2(-8.),vec2(8.))*px;
 vec4 inner=.5*(texture(g_Texture0,uv-dir/6.)+texture(g_Texture0,uv+dir/6.));
 vec4 outer=inner*.5+.25*(texture(g_Texture0,uv-dir*.5)+texture(g_Texture0,uv+dir*.5));
 float l=dot(outer.rgb,vec3(.299,.587,.114));
 pixel=(l<lo||l>hi)?inner:outer;
}";
const COMPOSE: &str = "#version 330 core
uniform sampler2D g_Texture0,g_Texture1;uniform vec4 tint;in vec2 uv;out vec4 pixel;
void main(){vec4 base=texture(g_Texture0,uv);vec4 fx=texture(g_Texture1,uv);
pixel=vec4(base.rgb*(1.-fx.a*tint.x)+fx.rgb*tint.x,base.a);}";

pub struct Lighting {
    depth: Tex,
    field: Tex,
    mask: Shader,
    trace: Shader,
    compose: Shader,
    params: Params,
    quality: [f32; 4],
    strength: f32,
    override_cast: bool,
}
impl Options {
    pub fn lighting(&self) -> bool {
        self.strength > 0 && (self.shadow > 0 || self.occlusion > 0 || self.volume_light > 0)
    }
}
impl Lighting {
    pub fn new(g: &mut Gpu, p: &Options) -> R<Self> {
        let samples = |q: usize| [0., 8., 16., 32.][q.min(3)];
        let mut params = Params::new();
        params.insert(
            "light".into(),
            vec![p.light_x as f32 / 100., 1. - p.light_y as f32 / 100.],
        );
        params.insert("relief".into(), vec![p.relief as f32 / 300.]);
        Ok(Self {
            depth: g.target("lighting-depth", g.screen.w / 2, g.screen.h / 2)?,
            field: g.target("lighting-field", g.screen.w / 2, g.screen.h / 2)?,
            mask: g.shader(VERT, MASK)?,
            trace: g.shader(VERT, include_str!("lighting.glsl"))?,
            compose: g.shader(VERT, COMPOSE)?,
            params,
            quality: [
                samples(p.shadow),
                samples(p.occlusion),
                samples(p.volume_light),
                p.soft as u8 as f32,
            ],
            strength: p.strength as f32 / 100.,
            override_cast: p.force_cast,
        })
    }
    pub fn clear(&self, g: &Gpu) {
        g.clear_target(self.depth, [0.; 3]);
    }
    pub fn layer(
        &self,
        g: &Gpu,
        t: Tex,
        vertices: &[Vertex],
        indices: &[u16],
        alpha: f32,
        z: f32,
        casts: bool,
    ) {
        let caster = if casts || self.override_cast { z } else { 0. };
        g.draw(
            &self.mask,
            &[t],
            self.depth,
            vertices,
            indices,
            1,
            [z, caster, 0., alpha],
            None,
        );
    }
    fn apply(&self, g: &Gpu, color: Tex) {
        g.draw(
            &self.trace,
            &[color, self.depth],
            self.field,
            &QUAD,
            &[],
            0,
            self.quality,
            Some((&self.params, &State::default())),
        );
        g.draw(
            &self.compose,
            &[color, self.field],
            g.screen,
            &QUAD,
            &[],
            0,
            [self.strength; 4],
            None,
        );
    }
}
impl Gpu {
    pub fn finish_frame(&mut self, out: &mut image::RgbaImage) -> R<()> {
        self.finish_to(out, None)
    }
    pub fn finish_to(&mut self, out: &mut image::RgbaImage, present: Present<'_>) -> R<()> {
        if self.lighting.is_some() {
            let color = self.capture()?;
            self.lighting.as_ref().unwrap().apply(self, color);
        }
        if crate::preferences::CURRENT.with_borrow(|p| p.aa) {
            let t = self.capture()?;
            if self.aa.is_none() {
                self.aa = Some(self.shader(VERT, AA)?);
            }
            self.draw(
                self.aa.as_ref().unwrap(),
                &[t],
                self.screen,
                &QUAD,
                &[],
                0,
                [1.; 4],
                None,
            );
        }
        #[cfg(windows)]
        if let Some(dx) = &self.dx {
            return dx.finish(
                self.blit.dx.as_ref().unwrap(),
                self.screen,
                out,
                present.is_none(),
            );
        }
        #[cfg(windows)]
        if self.present_gpu() && present.is_some() {
            if !out.is_empty() {
                *out = image::RgbaImage::default();
            }
            return Ok(());
        }
        self.read(out, present)
    }
    pub fn video_light(&mut self, out: &mut image::RgbaImage) -> R<()> {
        for px in out.pixels_mut() {
            px.0.swap(0, 2);
        }
        let t = self.image("video-frame", out, false)?;
        self.clear([0.; 3]);
        let quad = QUAD.map(|[x, y, u, v]| [x, y, u, 1. - v]);
        self.draw(&self.blit, &[t], self.screen, &quad, &[], 0, [1.; 4], None);
        self.finish_frame(out)
    }
}
#[test]
#[ignore = "private local lighting"]
fn collection_lighting() -> R<()> {
    let mut n = 0;
    for item in std::fs::read_dir(crate::folders::fixtures().join("Collection"))
        .map_err(err)?
        .flatten()
    {
        let path = item.path().join("project.json");
        crate::preferences::CURRENT.set(Options {
            aa: true,
            shadow: 2,
            soft: true,
            occlusion: 2,
            volume_light: 2,
            relief: 30,
            force_cast: true,
            ..Default::default()
        });
        let mut renderer = Renderer::open(&path, true, 1.)?;
        let mut frame = image::RgbaImage::new(0, 0);
        assert!(renderer.tick(0.5, None, &mut frame)?);
        assert!(
            frame
                .pixels()
                .any(|px| px[0] > 12 || px[1] > 12 || px[2] > 12)
        );
        n += 1;
    }
    assert_eq!(n, 14);
    Ok(())
}
#[test]
#[ignore = "requires OpenGL"]
fn lighting_passes() -> R<()> {
    let mut g = Gpu::open()?;
    let white = g.image(
        "lamp",
        &image::RgbaImage::from_pixel(1, 1, image::Rgba([200, 200, 200, 255])),
        false,
    )?;
    let mut render = |shadow, soft, occlusion, volume_light| -> R<Vec<u8>> {
        let p = Options {
            shadow,
            soft,
            occlusion,
            volume_light,
            strength: 100,
            light_x: 80,
            light_y: 25,
            ..Default::default()
        };
        g.lighting = Some(Lighting::new(&mut g, &p)?);
        g.clear([0.5; 3]);
        let rect = QUAD.map(|[x, y, u, v]| [x * 0.4, y * 0.4, u, v]);
        g.paint(white, &rect, &[], [1.; 4], 1);
        g.lighting
            .as_ref()
            .unwrap()
            .layer(&g, white, &rect, &[], 1., 0.5, true);
        let mut out = image::RgbaImage::new(1, 1);
        g.finish_frame(&mut out)?;
        Ok(out.into_raw())
    };
    let base = render(0, false, 0, 0)?;
    let dark = render(2, false, 0, 0)?;
    let soft = render(2, true, 0, 0)?;
    let ao = render(0, false, 2, 0)?;
    let shafts = render(0, false, 0, 2)?;
    assert!(dark.iter().zip(&base).any(|(a, b)| a < b));
    assert!(soft != dark && soft != base);
    assert!(ao.iter().zip(&base).any(|(a, b)| a < b));
    assert!(shafts.iter().zip(&base).any(|(a, b)| a > b));
    Ok(())
}
