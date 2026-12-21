use super::*;
use glow::{self as g, HasContext};
pub type Vertex = [f32; 4];
pub const QUAD: [Vertex; 4] = [
    [-1., -1., 0., 0.],
    [1., -1., 1., 0.],
    [-1., 1., 0., 1.],
    [1., 1., 1., 1.],
];
#[derive(Copy, Clone)]
pub struct Tex {
    pub id: g::Texture,
    pub atlas: atlas::Atlas,
    #[cfg(all(test, windows))]
    pub bytes_per_pixel: u64,
    pub fb: Option<g::Framebuffer>,
    pub w: i32,
    pub h: i32,
}
pub struct Shader {
    pub id: g::Program,
    uniforms: Vec<(g::ActiveUniform, g::UniformLocation)>,
}
pub struct Gpu {
    pub aa: Option<Shader>,
    blend_program: Option<Shader>,
    pub lighting: Option<lighting::Lighting>,
    gl: g::Context,
    pub screen: Tex,
    pub blit: Shader,
    pack: g::Buffer,
    geometry: g::VertexArray,
    quad_vao: g::VertexArray,
    vbo: g::Buffer,
    ibo: g::Buffer,
    pub pool: HashMap<String, Tex>,
    _surface: context::Surface,
}
pub struct State {
    pub time: f32,
    pub dt: f32,
    pub mouse: [f32; 2],
    pub prev: [f32; 2],
    pub down: bool,
    pub spectrum: audio::Spectrum,
}
impl State {
    // Preserve narrow peaks when scripts request fewer bands than the FFT produces.
    pub fn band(&self, index: usize, count: usize) -> f32 {
        (self.channel_band(0, index, count) + self.channel_band(1, index, count)) * 0.5
    }
    fn channel_band(&self, channel: usize, index: usize, count: usize) -> f32 {
        self.spectrum[channel][index * 128 / count..(index + 1) * 128 / count]
            .iter()
            .copied()
            .fold(0.0, f32::max)
    }
}
impl Default for State {
    fn default() -> Self {
        Self {
            time: 0.,
            dt: 0.,
            mouse: [0.5; 2],
            prev: [0.5; 2],
            down: false,
            spectrum: [[0.; 128]; 2],
        }
    }
}
pub type Params = HashMap<String, Vec<f32>>;
fn texture_index(name: &str) -> usize {
    name.strip_prefix("g_Texture")
        .and_then(|s| s.as_bytes().first())
        .filter(|v| v.is_ascii_digit())
        .map_or(0, |v| (v - b'0') as usize)
}
impl Shader {
    pub fn uses_texture(&self, index: usize) -> bool {
        self.uniforms
            .iter()
            .any(|(u, _)| u.name.starts_with("g_Texture") && texture_index(&u.name) == index)
    }
    pub fn audio(&self) -> bool {
        self.uniforms
            .iter()
            .any(|(u, _)| u.name.contains("AudioSpectrum"))
    }
    // Each authored pass owns its linked program. Static parameter values
    // and texture dimensions persist until the scene is rebuilt.
    pub fn keep_dynamic(&mut self, reactive: &[(String, usize, usize, f32, f32)]) {
        self.uniforms.retain(|(u, _)| {
            let k = u.name.as_str();
            u.utype == g::SAMPLER_2D
                || matches!(
                    k,
                    "g_Time"
                        | "g_Frametime"
                        | "g_PointerPosition"
                        | "g_PointerPositionLast"
                        | "g_PointerState"
                )
                || k.contains("AudioSpectrum")
                || reactive.iter().any(|p| p.0 == k)
        });
    }
    pub fn new(gl: &g::Context, v: &str, f: &str) -> R<Self> {
        unsafe {
            let id = gl.create_program()?;
            let mut stages = Vec::new();
            for (kind, code) in [(g::VERTEX_SHADER, v), (g::FRAGMENT_SHADER, f)] {
                let sh = gl.create_shader(kind)?;
                gl.shader_source(sh, code);
                gl.compile_shader(sh);
                if !gl.get_shader_compile_status(sh) {
                    return Err(gl.get_shader_info_log(sh));
                }
                gl.attach_shader(id, sh);
                stages.push(sh);
                gl.delete_shader(sh);
            }
            gl.bind_attrib_location(id, 0, "a_Position");
            gl.bind_attrib_location(id, 1, "a_TexCoord");
            gl.bind_attrib_location(id, 2, "a_SpriteTint");
            gl.link_program(id);
            for sh in stages {
                gl.detach_shader(id, sh);
            }
            if !gl.get_program_link_status(id) {
                return Err(gl.get_program_info_log(id));
            }
            gl.use_program(Some(id));
            let uniforms = (0..gl.get_active_uniforms(id))
                .filter_map(|i| {
                    let u = gl.get_active_uniform(id, i)?;
                    let loc = gl.get_uniform_location(id, &u.name)?;
                    if u.utype == g::FLOAT_MAT4 {
                        gl.uniform_matrix_4_f32_slice(
                            Some(&loc),
                            false,
                            &glam::Mat4::IDENTITY.to_cols_array(),
                        );
                        return None;
                    }
                    if u.utype == g::SAMPLER_2D {
                        gl.uniform_1_i32(Some(&loc), texture_index(&u.name) as i32);
                    }
                    Some((u, loc))
                })
                .collect();
            Ok(Self { id, uniforms })
        }
    }
}
// Pick a narrower GPU format only after proving that all channels
// can be reconstructed exactly. Masks with alpha or an independent blue channel stay RGBA.
fn mask_format(bytes: &[u8]) -> (u32, u32) {
    let mut gray = true;
    let mut red = true;
    let mut zero = true;
    for px in bytes.chunks_exact(4) {
        gray &= px[0] == px[1];
        red &= px[0] == px[2];
        zero &= px[2] == 0;
        if px[3] != 255 || !(red || zero) {
            return (g::RGBA8, g::BLUE);
        }
    }
    (
        if gray { g::R8 } else { g::RG8 },
        if red { g::RED } else { g::ZERO },
    )
}
enum Layout {
    Stream,
    Color,
    Mask,
    Opacity,
    IntensityAlpha,
}
fn texture(
    gl: &g::Context,
    w: i32,
    h: i32,
    rgba: Option<&[u8]>,
    repeat: bool,
    layout: Layout,
) -> R<Tex> {
    unsafe {
        if !(1..=8192).contains(&w) || !(1..=8192).contains(&h) {
            return Err("Unexpected texture size".into());
        }
        let id = gl.create_texture()?;
        gl.bind_texture(g::TEXTURE_2D, Some(id));
        for k in [g::TEXTURE_MIN_FILTER, g::TEXTURE_MAG_FILTER] {
            gl.tex_parameter_i32(g::TEXTURE_2D, k, g::LINEAR as _)
        }
        for k in [g::TEXTURE_WRAP_S, g::TEXTURE_WRAP_T] {
            gl.tex_parameter_i32(
                g::TEXTURE_2D,
                k,
                if repeat { g::REPEAT } else { g::CLAMP_TO_EDGE } as _,
            )
        }
        let (format, blue) = match layout {
            Layout::Color | Layout::Stream => (g::RGBA8, g::BLUE),
            Layout::Mask => mask_format(rgba.unwrap_or_default()),
            Layout::Opacity => (g::R8, g::ONE),
            Layout::IntensityAlpha => (g::RG8, g::RED),
        };
        if matches!(layout, Layout::Opacity | Layout::IntensityAlpha) {
            for component in [g::TEXTURE_SWIZZLE_R, g::TEXTURE_SWIZZLE_G] {
                gl.tex_parameter_i32(g::TEXTURE_2D, component, blue as _);
            }
            let alpha = if format == g::R8 { g::RED } else { g::GREEN };
            gl.tex_parameter_i32(g::TEXTURE_2D, g::TEXTURE_SWIZZLE_A, alpha as _);
        } else if format == g::R8 {
            gl.tex_parameter_i32(g::TEXTURE_2D, g::TEXTURE_SWIZZLE_G, g::RED as _);
        }
        if format != g::RGBA8 {
            gl.tex_parameter_i32(g::TEXTURE_2D, g::TEXTURE_SWIZZLE_B, blue as _);
        }
        if gl.supported_extensions().contains("GL_ARB_texture_storage") {
            gl.tex_storage_2d(g::TEXTURE_2D, 1, format, w, h);
            if let Some(bytes) = rgba {
                gl.tex_sub_image_2d(
                    g::TEXTURE_2D,
                    0,
                    0,
                    0,
                    w,
                    h,
                    g::RGBA,
                    g::UNSIGNED_BYTE,
                    g::PixelUnpackData::Slice(Some(bytes)),
                );
            }
        } else {
            gl.tex_image_2d(
                g::TEXTURE_2D,
                0,
                format as _,
                w,
                h,
                0,
                g::RGBA,
                g::UNSIGNED_BYTE,
                g::PixelUnpackData::Slice(rgba),
            );
        }
        let fb = if rgba.is_none() && !matches!(layout, Layout::Stream) {
            let f = gl.create_framebuffer()?;
            gl.bind_framebuffer(g::FRAMEBUFFER, Some(f));
            gl.framebuffer_texture_2d(
                g::FRAMEBUFFER,
                g::COLOR_ATTACHMENT0,
                g::TEXTURE_2D,
                Some(id),
                0,
            );
            if gl.check_framebuffer_status(g::FRAMEBUFFER) != g::FRAMEBUFFER_COMPLETE {
                return Err("Framebuffer allocation failed".into());
            }
            gl.clear_color(0., 0., 0., 0.);
            gl.clear(g::COLOR_BUFFER_BIT);
            Some(f)
        } else {
            None
        };
        Ok(Tex {
            atlas: Default::default(),
            id,
            fb,
            w,
            h,
            #[cfg(all(test, windows))]
            bytes_per_pixel: match format {
                g::R8 => 1,
                g::RG8 => 2,
                _ => 4,
            },
        })
    }
}
impl Gpu {
    pub fn open() -> R<Self> {
        unsafe {
            let (surface, gl) = context::Surface::open()?;
            if (gl.version().major, gl.version().minor) < (3, 3) {
                return Err("Caerascape needs desktop OpenGL 3.3".into());
            }
            let blit = Shader::new(
                &gl,
                "#version 330 core\nin vec2 a_Position;in vec2 a_TexCoord;in vec4 a_SpriteTint;out vec4 color;out vec2 uv;void main(){gl_Position=vec4(a_Position,0.,1.);uv=a_TexCoord;color=a_SpriteTint;}",
                "#version 330 core\nuniform sampler2D g_Texture0;in vec4 color;in vec2 uv;out vec4 pixel;void main(){pixel=texture(g_Texture0,uv)*color;}",
            )?;
            let (w, h) = crate::preferences::CURRENT.with_borrow(|p| p.canvas);
            let screen = texture(&gl, w, h, None, false, Layout::Color)?;
            // A full-screen pass never changes its geometry. Keep its vertices
            // resident rather than streaming a fresh buffer per shader pass.
            let quad_vao = gl.create_vertex_array()?;
            gl.bind_vertex_array(Some(quad_vao));
            let quad_buffer = gl.create_buffer()?;
            gl.bind_buffer(g::ARRAY_BUFFER, Some(quad_buffer));
            gl.buffer_data_u8_slice(g::ARRAY_BUFFER, bytemuck::cast_slice(&QUAD), g::STATIC_DRAW);
            for i in 0..2 {
                gl.enable_vertex_attrib_array(i);
                gl.vertex_attrib_pointer_f32(i, 2, g::FLOAT, false, 16, i as i32 * 8)
            }
            let geometry = gl.create_vertex_array()?;
            gl.bind_vertex_array(Some(geometry));
            let pack = gl.create_buffer()?;
            gl.bind_buffer(g::PIXEL_PACK_BUFFER, Some(pack));
            gl.buffer_data_size(g::PIXEL_PACK_BUFFER, w * h * 4, g::STREAM_READ);
            gl.bind_buffer(g::PIXEL_PACK_BUFFER, None);
            let vbo = gl.create_buffer()?;
            let ibo = gl.create_buffer()?;
            gl.bind_buffer(g::ARRAY_BUFFER, Some(vbo));
            gl.bind_buffer(g::ELEMENT_ARRAY_BUFFER, Some(ibo));
            for i in 0..2 {
                gl.enable_vertex_attrib_array(i);
                gl.vertex_attrib_pointer_f32(i, 2, g::FLOAT, false, 16, i as i32 * 8)
            }
            let mut gpu = Self {
                aa: None,
                blend_program: None,
                lighting: None,
                gl,
                screen,
                blit,
                pack,
                geometry,
                quad_vao,
                vbo,
                ibo,
                pool: HashMap::new(),
                _surface: surface,
            };
            crate::preferences::CURRENT.with_borrow(|p| -> R<()> {
                if p.lighting() {
                    gpu.lighting = Some(lighting::Lighting::new(&mut gpu, p)?);
                }
                Ok(())
            })?;
            Ok(gpu)
        }
    }
    #[cfg(windows)]
    pub fn vram_kib(&self) -> Option<i32> {
        self.gl
            .supported_extensions()
            .contains("GL_NVX_gpu_memory_info")
            .then(|| unsafe { self.gl.get_parameter_i32(0x9049) })
    }
    pub fn shader(&self, v: &str, f: &str) -> R<Shader> {
        Shader::new(&self.gl, v, f)
    }
    // Send large uncompressed TEX maps to GL in strips without a second
    // frame-sized CPU allocation. Preserve authored atlas coordinates.
    pub fn raw_map(&mut self, key: &str, path: &Path, w: i32, h: i32) -> R<Tex> {
        let file = std::fs::File::open(path).map_err(err)?;
        if !(1..=8192).contains(&w)
            || !(1..=8192).contains(&h)
            || file.metadata().map_err(err)?.len() != w as u64 * h as u64 * 4
        {
            return Err("Invalid raw map dimensions".into());
        }
        self.upload_rgba(key, file, w, h)
    }
    pub fn upload_rgba(
        &mut self,
        key: &str,
        mut file: impl std::io::Read,
        w: i32,
        h: i32,
    ) -> R<Tex> {
        let (width, height) = fx::texture_size(w as u32, h as u32);
        if (width, height) != (w as u32, h as u32) {
            let img = reduce_rgba(&mut file, w as u32, h as u32, width, height)?;
            return self.image(key, &img, false);
        }
        let gl = &self.gl;
        let t = texture(gl, w, h, None, false, Layout::Stream)?;
        let stride = w as usize * 4;
        let mut strip = vec![0; stride * 64];
        for y in (0..h).step_by(64) {
            let rows = (h - y).min(64);
            let bytes = &mut strip[..stride * rows as usize];
            file.read_exact(bytes).map_err(err)?;
            unsafe {
                gl.tex_sub_image_2d(
                    g::TEXTURE_2D,
                    0,
                    0,
                    y,
                    w,
                    rows,
                    g::RGBA,
                    g::UNSIGNED_BYTE,
                    g::PixelUnpackData::Slice(Some(bytes)),
                );
            }
        }
        self.pool.insert(key.to_owned(), t);
        Ok(t)
    }
    pub fn action_page(&mut self, key: &str, w: i32, h: i32, bytes: &[u8]) -> R<Tex> {
        self.release_image(key);
        let gl = &self.gl;
        if !gl
            .supported_extensions()
            .contains("GL_EXT_texture_compression_s3tc")
        {
            let mut pixels = vec![0u32; (w * h) as usize];
            texture2ddecoder::decode_bc3(bytes, w as _, h as _, &mut pixels).map_err(err)?;
            let mut img = image::RgbaImage::new(w as _, h as _);
            for (p, v) in img.pixels_mut().zip(pixels) {
                let [b, g, r, a] = v.to_le_bytes();
                p.0 = [r, g, b, a];
            }
            return self.image(key, &img, false);
        }
        unsafe {
            let id = gl.create_texture()?;
            gl.bind_texture(g::TEXTURE_2D, Some(id));
            for k in [g::TEXTURE_MIN_FILTER, g::TEXTURE_MAG_FILTER] {
                gl.tex_parameter_i32(g::TEXTURE_2D, k, g::LINEAR as _);
            }
            gl.compressed_tex_image_2d(g::TEXTURE_2D, 0, 0x83F3, w, h, 0, bytes.len() as _, bytes);
            let tex = Tex {
                id,
                w,
                h,
                fb: None,
                atlas: Default::default(),
                #[cfg(all(test, windows))]
                bytes_per_pixel: 1,
            };
            self.pool.insert(key.to_owned(), tex);
            Ok(tex)
        }
    }
    pub fn release_image(&mut self, key: &str) {
        if let Some(t) = self.pool.remove(key) {
            unsafe { self.gl.delete_texture(t.id) }
        }
    }
    pub fn particle_sheet(&self, img: &image::RgbaImage, opacity_only: bool) -> R<Tex> {
        texture(
            &self.gl,
            img.width() as _,
            img.height() as _,
            Some(img.as_raw()),
            false,
            if opacity_only {
                Layout::Opacity
            } else {
                Layout::IntensityAlpha
            },
        )
    }
    pub fn image(&mut self, key: &str, img: &image::RgbaImage, repeat: bool) -> R<Tex> {
        unsafe {
            let gl = &self.gl;
            if let Some(&t) = self.pool.get(key) {
                if (t.w, t.h) != (img.width() as i32, img.height() as i32) {
                    return Err("Texture dimensions changed".into());
                }
                gl.bind_texture(g::TEXTURE_2D, Some(t.id));
                gl.tex_sub_image_2d(
                    g::TEXTURE_2D,
                    0,
                    0,
                    0,
                    t.w,
                    t.h,
                    g::RGBA,
                    g::UNSIGNED_BYTE,
                    g::PixelUnpackData::Slice(Some(img.as_raw())),
                );
                return Ok(t);
            }
            let t = texture(
                gl,
                img.width() as _,
                img.height() as _,
                Some(img.as_raw()),
                repeat,
                if key.contains("masks/") || key.ends_with(" mask") || key.starts_with("pattern/") {
                    Layout::Mask
                } else {
                    Layout::Color
                },
            )?;
            self.pool.insert(key.into(), t);
            Ok(t)
        }
    }
    pub fn target(&mut self, name: &str, w: i32, h: i32) -> R<Tex> {
        let key = format!("{name}@{w}x{h}");
        if let Some(t) = self.pool.get(&key) {
            return Ok(*t);
        }
        let t = texture(&self.gl, w, h, None, false, Layout::Color)?;
        self.pool.insert(key, t);
        Ok(t)
    }
    pub fn capture(&mut self) -> R<Tex> {
        unsafe {
            let t = self.target("copy", self.screen.w, self.screen.h)?;
            let gl = &self.gl;
            gl.bind_framebuffer(g::FRAMEBUFFER, self.screen.fb);
            gl.bind_texture(g::TEXTURE_2D, Some(t.id));
            gl.copy_tex_sub_image_2d(g::TEXTURE_2D, 0, 0, 0, 0, 0, self.screen.w, self.screen.h);
            Ok(t)
        }
    }
    pub fn clear(&self, color: [f32; 3]) {
        if let Some(l) = &self.lighting {
            l.clear(self);
        }
        self.clear_target(self.screen, color);
    }
    pub fn clear_target(&self, target: Tex, color: [f32; 3]) {
        unsafe {
            self.gl.bind_framebuffer(g::FRAMEBUFFER, target.fb);
            self.gl.clear_color(color[0], color[1], color[2], 1.);
            self.gl.clear(g::COLOR_BUFFER_BIT)
        }
    }
    pub fn read(&self, out: &mut image::RgbaImage, present: Present<'_>) -> R<()> {
        unsafe {
            let (w, h) = (self.screen.w, self.screen.h);
            let stride = w as usize * 4;
            let len = stride * h as usize;
            if present.is_none() && out.dimensions() != (w as u32, h as u32) {
                *out = image::RgbaImage::new(w as u32, h as u32)
            }
            // Stage the transfer before waiting. A direct read into system memory
            // makes some drivers spin until every preceding draw completes.
            let gl = &self.gl;
            gl.bind_framebuffer(g::FRAMEBUFFER, self.screen.fb);
            gl.bind_buffer(g::PIXEL_PACK_BUFFER, Some(self.pack));
            gl.read_pixels(
                0,
                0,
                w,
                h,
                g::BGRA,
                g::UNSIGNED_BYTE,
                g::PixelPackData::BufferOffset(0),
            );
            let fence = gl.fence_sync(g::SYNC_GPU_COMMANDS_COMPLETE, 0)?;
            gl.flush();
            let start = std::time::Instant::now();
            while gl.client_wait_sync(fence, 0, 0) == g::TIMEOUT_EXPIRED
                && start.elapsed().as_millis() < 48
            {
                std::thread::sleep(std::time::Duration::from_micros(900));
            }
            gl.delete_sync(fence);
            let ptr = gl.map_buffer_range(g::PIXEL_PACK_BUFFER, 0, len as i32, g::MAP_READ_BIT);
            if ptr.is_null() {
                gl.bind_buffer(g::PIXEL_PACK_BUFFER, None);
                return Err("GPU readback failed".into());
            }
            // Keep the mapped slice borrowed only through the synchronous DIB call.
            let pixels = std::slice::from_raw_parts(ptr, len);
            let result = if let Some(draw) = present {
                if !out.is_empty() {
                    *out = image::RgbaImage::new(0, 0);
                }
                draw(pixels)
            } else {
                for (dst, src) in out
                    .as_mut()
                    .chunks_exact_mut(stride)
                    .rev()
                    .zip(pixels.chunks_exact(stride))
                {
                    dst.copy_from_slice(src);
                }
                Ok(())
            };
            gl.unmap_buffer(g::PIXEL_PACK_BUFFER);
            gl.bind_buffer(g::PIXEL_PACK_BUFFER, None);
            let error = self.gl.get_error();
            if error != 0 {
                return Err(format!("OpenGL error {error:x}"));
            }

            result
        }
    }
    pub fn blend_layer(
        &mut self,
        src: Tex,
        vertices: &[Vertex],
        tint: [f32; 4],
        mode: f32,
    ) -> R<()> {
        let previous = self.capture()?;
        if self.blend_program.is_none() {
            self.blend_program=Some(self.shader("#version 330 core\nin vec2 a_Position;in vec2 a_TexCoord;out vec2 uv;void main(){gl_Position=vec4(a_Position,0.,1.);uv=a_TexCoord;}",
 concat!("#version 330 core\n",include_str!("shared.glsl"),"\nuniform sampler2D g_Texture0,g_Texture1;uniform vec4 tint;uniform float mode;in vec2 uv;out vec4 pixel;
 void main(){vec4 fg=texture(g_Texture0,uv)*tint;vec3 bg=texture(g_Texture1,gl_FragCoord.xy/vec2(textureSize(g_Texture1,0))).rgb;pixel=vec4(ApplyBlending(int(mode),bg,fg.rgb,fg.a),1.);}"))?);
        }
        let p = Params::from([("mode".into(), vec![mode])]);
        self.draw(
            self.blend_program.as_ref().unwrap(),
            &[src, previous],
            self.screen,
            vertices,
            &[],
            1,
            tint,
            Some((&p, &State::default())),
        );
        Ok(())
    }
    // Consecutive sprites share the texture and blend mode. Interleave
    // vertex colors and restore the regular quad layout after each batch.
    pub fn sprites(&self, t: Tex, vertices: &[[f32; 8]], blend: u8) {
        if vertices.is_empty() {
            return;
        }
        unsafe {
            let gl = &self.gl;
            gl.bind_framebuffer(g::FRAMEBUFFER, self.screen.fb);
            gl.viewport(0, 0, self.screen.w, self.screen.h);
            gl.enable(g::BLEND);
            gl.blend_func_separate(
                g::SRC_ALPHA,
                if blend == 2 {
                    g::ONE
                } else {
                    g::ONE_MINUS_SRC_ALPHA
                },
                g::ONE,
                g::ONE_MINUS_SRC_ALPHA,
            );
            gl.use_program(Some(self.blit.id));
            gl.active_texture(g::TEXTURE0);
            gl.bind_texture(g::TEXTURE_2D, Some(t.id));
            gl.bind_buffer(g::ARRAY_BUFFER, Some(self.vbo));
            gl.buffer_data_u8_slice(
                g::ARRAY_BUFFER,
                bytemuck::cast_slice(vertices),
                g::STREAM_DRAW,
            );
            gl.enable_vertex_attrib_array(2);
            gl.vertex_attrib_pointer_f32(0, 2, g::FLOAT, false, 32, 0);
            gl.vertex_attrib_pointer_f32(1, 2, g::FLOAT, false, 32, 8);
            gl.vertex_attrib_pointer_f32(2, 4, g::FLOAT, false, 32, 16);
            gl.draw_arrays(g::TRIANGLES, 0, vertices.len() as i32);
            gl.disable_vertex_attrib_array(2);
            gl.vertex_attrib_pointer_f32(0, 2, g::FLOAT, false, 16, 0);
            gl.vertex_attrib_pointer_f32(1, 2, g::FLOAT, false, 16, 8);
        }
    }
    pub fn paint(&self, t: Tex, verts: &[Vertex], idx: &[u16], color: [f32; 4], blend: u8) {
        self.draw(
            &self.blit,
            &[t],
            self.screen,
            verts,
            idx,
            blend,
            color,
            None,
        )
    }
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        program: &Shader,
        inputs: &[Tex],
        dest: Tex,
        verts: &[Vertex],
        idx: &[u16],
        blend: u8,
        tint: [f32; 4],
        params: Option<(&Params, &State)>,
    ) {
        unsafe {
            let gl = &self.gl;
            gl.bind_framebuffer(g::FRAMEBUFFER, dest.fb);
            gl.viewport(0, 0, dest.w, dest.h);
            if blend == 0 {
                gl.disable(g::BLEND);
                gl.clear_color(0., 0., 0., 0.);
                gl.clear(g::COLOR_BUFFER_BIT)
            } else {
                gl.enable(g::BLEND);
                let (a, b) = match blend {
                    2 => (g::SRC_ALPHA, g::ONE),
                    3 => (g::DST_COLOR, g::ONE_MINUS_SRC_ALPHA),
                    4 => (g::ONE, g::ONE_MINUS_SRC_COLOR),
                    _ => (g::SRC_ALPHA, g::ONE_MINUS_SRC_ALPHA),
                };
                gl.blend_func_separate(a, b, g::ONE, g::ONE_MINUS_SRC_ALPHA)
            }
            gl.use_program(Some(program.id));
            if program.id == self.blit.id {
                gl.vertex_attrib_4_f32(2, tint[0], tint[1], tint[2], tint[3]);
            }
            for (u, loc) in &program.uniforms {
                let l = Some(loc);
                let k = u.name.as_str();
                let j = texture_index(k);
                let t = inputs.get(j).unwrap_or(&inputs[0]);
                if u.utype == g::SAMPLER_2D {
                    gl.active_texture(g::TEXTURE0 + j as u32);
                    gl.bind_texture(g::TEXTURE_2D, Some(t.id));
                    continue;
                }
                if k == "tint" {
                    gl.uniform_4_f32_slice(l, &tint);
                    continue;
                }
                let Some((p, s)) = params else { continue };
                let x: &[f32] = match k {
                    // Blur and depth-of-field passes divide the two components
                    // of texelSize * resolution. Missing texel sizes yield NaNs.
                    "g_TexelSize" => &[1. / dest.w as f32, 1. / dest.h as f32],
                    "g_Time" => &[s.time],
                    "g_Frametime" => &[s.dt],
                    "g_PointerPosition" => &s.mouse,
                    "g_PointerPositionLast" => &s.prev,
                    "g_PointerState" => &[s.down as u8 as f32, 0., s.down as u8 as f32, 0.],
                    "g_Screen" => &[
                        self.screen.w as f32,
                        self.screen.h as f32,
                        1. / self.screen.w as f32,
                        1. / self.screen.h as f32,
                    ],
                    _ if k.contains("AudioSpectrum") => {
                        let count = (u.size as usize).clamp(1, 128);
                        let channel = usize::from(k.contains("Right"));
                        let mut values = [0.; 128];
                        for (i, v) in values[..count].iter_mut().enumerate() {
                            *v = s.channel_band(channel, i, count);
                        }
                        gl.uniform_1_f32_slice(l, &values[..count]);
                        continue;
                    }
                    _ if k.starts_with("g_Texture") && k.contains("Resolution") => {
                        &[t.w as f32, t.h as f32, t.w as f32, t.h as f32]
                    }
                    _ => match p.get(k) {
                        Some(x) => x,
                        None => continue,
                    },
                };
                let mut a = [0.; 4];
                let n = x.len().min(4);
                a[..n].copy_from_slice(&x[..n]);
                match u.utype {
                    g::FLOAT => gl.uniform_1_f32(l, a[0]),
                    g::INT | g::BOOL => gl.uniform_1_i32(l, a[0] as _),
                    g::FLOAT_VEC2 => gl.uniform_2_f32_slice(l, &a[..2]),
                    g::FLOAT_VEC3 => gl.uniform_3_f32_slice(l, &a[..3]),
                    g::FLOAT_VEC4 => gl.uniform_4_f32_slice(l, &a),
                    _ => {}
                }
            }
            if idx.is_empty() && verts == QUAD {
                gl.bind_vertex_array(Some(self.quad_vao));
                gl.draw_arrays(g::TRIANGLE_STRIP, 0, 4);
                gl.bind_vertex_array(Some(self.geometry));
                return;
            }
            gl.bind_buffer(g::ARRAY_BUFFER, Some(self.vbo));
            gl.buffer_data_u8_slice(g::ARRAY_BUFFER, bytemuck::cast_slice(verts), g::STREAM_DRAW);
            if idx.is_empty() {
                gl.draw_arrays(g::TRIANGLE_STRIP, 0, verts.len() as _)
            } else {
                gl.bind_buffer(g::ELEMENT_ARRAY_BUFFER, Some(self.ibo));
                gl.buffer_data_u8_slice(
                    g::ELEMENT_ARRAY_BUFFER,
                    bytemuck::cast_slice(idx),
                    g::STREAM_DRAW,
                );
                gl.draw_elements(g::TRIANGLES, idx.len() as _, g::UNSIGNED_SHORT, 0)
            }
        }
    }
}

#[test]
#[ignore = "desktop GPU with OpenGL 3.3"]
fn mask_channels_roundtrip() -> R<()> {
    let mut gpu = Gpu::open()?;
    let mut out = image::RgbaImage::default();
    for (n, rgba) in [
        [80, 80, 80, 255],
        [80, 99, 80, 255],
        [100, 120, 0, 255],
        [33, 94, 67, 104],
    ]
    .into_iter()
    .enumerate()
    {
        let img = image::RgbaImage::from_pixel(3, 5, image::Rgba(rgba));
        let t = gpu.image(&format!("masks/{n}"), &img, false)?;
        gpu.paint(t, &QUAD, &[], [1.; 4], 0);
        gpu.read(&mut out, None)?;
        let [r, g, b, a] = rgba;
        assert_eq!(out.get_pixel(40, 80).0, [b, g, r, a]);
    }
    Ok(())
}

#[test]
#[ignore = "desktop GPU with OpenGL 3.3"]
fn particle_channels_survive_gpu_sampling() -> R<()> {
    let gpu = Gpu::open()?;
    let img = image::RgbaImage::from_pixel(3, 5, image::Rgba([91, 37, 91, 255]));
    let mut out = image::RgbaImage::default();
    for (opacity_only, expected) in [(true, [255, 255, 255, 91]), (false, [91, 91, 91, 37])] {
        let tex = gpu.particle_sheet(&img, opacity_only)?;
        gpu.paint(tex, &QUAD, &[], [1.; 4], 0);
        gpu.read(&mut out, None)?;
        assert_eq!(out.get_pixel(7, 11).0, expected);
        #[cfg(windows)]
        assert_eq!(tex.bytes_per_pixel, if opacity_only { 1 } else { 2 });
    }
    Ok(())
}

#[test]
#[ignore = "desktop GPU with OpenGL 3.3"]
fn sprites_match_separate_draws() -> R<()> {
    let mut gpu = Gpu::open()?;
    let dot = gpu.image(
        "dot",
        &image::RgbaImage::from_pixel(1, 1, image::Rgba([255; 4])),
        false,
    )?;
    let colors = [[1., 0., 0., 0.5], [0., 0., 1., 0.25]];
    let mut separated = image::RgbaImage::default();
    let mut batched = image::RgbaImage::default();
    for mode in [1, 2] {
        gpu.clear([0.; 3]);
        let mut data = Vec::new();
        for c in colors {
            gpu.paint(dot, &QUAD, &[], c, mode);
            for j in [0, 1, 2, 2, 1, 3] {
                let [x, y, u, v] = QUAD[j];
                data.push([x, y, u, v, c[0], c[1], c[2], c[3]]);
            }
        }
        gpu.read(&mut separated, None)?;
        gpu.clear([0.; 3]);
        gpu.sprites(dot, &data, mode);
        gpu.read(&mut batched, None)?;
        assert!(batched == separated, "Sprite colors or blending changed");
        gpu.paint(dot, &QUAD, &[], [0., 1., 0., 1.], 1);
        gpu.read(&mut batched, None)?;
        assert_eq!(batched.get_pixel(300, 300).0, [0, 255, 0, 255]);
    }
    Ok(())
}

#[test]
#[ignore = "desktop GPU with OpenGL 3.3"]
fn mapped_bottom_up_matches_top_down() -> R<()> {
    let mut gpu = Gpu::open()?;
    let white = gpu.image(
        "dot",
        &image::RgbaImage::from_pixel(1, 1, image::Rgba([255; 4])),
        false,
    )?;
    gpu.clear([0., 0., 1.]);
    let top = QUAD.map(|[x, y, u, v]| [x, y * 0.5 + 0.5, u, v]);
    gpu.paint(white, &top, &[], [1., 0., 0., 1.], 1);
    let mut reference = image::RgbaImage::default();
    gpu.read(&mut reference, None)?;
    assert_eq!(reference.get_pixel(5, 0).0, [0, 0, 255, 255]);
    let stride = reference.width() as usize * 4;
    let mut staging = reference.clone();
    gpu.read(
        &mut staging,
        Some(&|bottom_up| {
            assert_eq!(&bottom_up[..4], &[255, 0, 0, 255]);
            assert!(
                bottom_up
                    .chunks_exact(stride)
                    .rev()
                    .eq(reference.as_raw().chunks_exact(stride))
            );
            Ok(())
        }),
    )?;
    assert!(staging.is_empty());
    assert!(
        gpu.read(&mut staging, Some(&|_| Err("mock failure".into())))
            .is_err()
    );
    gpu.read(&mut staging, None)?;
    assert!(staging == reference);
    Ok(())
}

// Reduce each output row from its corresponding source rows. A full-size
// coastal atlas would otherwise need another 184 MiB of temporary storage.
fn reduce_rgba(
    mut file: impl std::io::Read,
    w: u32,
    h: u32,
    width: u32,
    height: u32,
) -> R<image::RgbaImage> {
    let mut out = image::RgbaImage::new(width, height);
    let mut strip = vec![0; (w * h.div_ceil(height) * 4) as usize];
    let mut start = 0;
    for (i, dst) in out
        .as_mut()
        .chunks_exact_mut(width as usize * 4)
        .enumerate()
    {
        let end = ((i as u32 + 1) * h).div_ceil(height);
        let rows = end - start;
        let bytes = &mut strip[..(w * rows * 4) as usize];
        file.read_exact(bytes).map_err(err)?;
        let src = image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(w, rows, &*bytes).unwrap();
        dst.copy_from_slice(&image::imageops::thumbnail(&src, width, 1));
        start = end;
    }
    Ok(out)
}

#[test]
fn streamed_reduction() {
    let src = image::RgbaImage::from_fn(7, 11, |x, y| image::Rgba([x as u8, y as u8, 20, 255]));
    let expected = image::imageops::thumbnail(&src, 3, 4);
    assert_eq!(
        reduce_rgba(&src.as_raw()[..], 7, 11, 3, 4).unwrap(),
        expected
    );
    assert!(reduce_rgba(&src.as_raw()[..src.len() - 1], 7, 11, 3, 4).is_err());
}
