//! Single-threaded D3D11 renderer for textured quads.
use super::*;
pub(super) mod pipeline;
use windows::{
    Win32::{
        Foundation::HWND,
        Graphics::{
            Direct3D::*,
            Direct3D11::*,
            DirectComposition::*,
            Dxgi::{Common::*, *},
        },
    },
    core::{Interface, Result as WinResult},
};

struct Texture {
    resource: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
    w: u32,
    h: u32,
}
pub(super) struct Device {
    dev: ID3D11Device,
    ctx: ID3D11DeviceContext,
    pub(super) chain: IDXGISwapChain1,
    window: IDCompositionTarget,
    _visual: IDCompositionVisual,
    composition: IDCompositionDevice,
    target: ID3D11RenderTargetView,
    params: ID3D11Buffer,
    samplers: [Option<ID3D11SamplerState>; 2],
}
impl Drop for Device {
    fn drop(&mut self) {
        unsafe {
            let _ = self.window.SetRoot(None);
            let _ = self.composition.Commit();
            self.ctx.ClearState();
            self.ctx.Flush();
        }
    }
}
impl Device {
    fn new(hwnd: HWND, width: u32, height: u32) -> WinResult<Self> {
        unsafe {
            let mut dev = None;
            let mut ctx = None;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                Default::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT
                    | D3D11_CREATE_DEVICE_SINGLETHREADED
                    | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS,
                None,
                D3D11_SDK_VERSION,
                Some(&mut dev),
                None,
                Some(&mut ctx),
            )?;
            let dev = dev.unwrap();
            let ctx = ctx.unwrap();
            Self::from_device(hwnd, width, height, dev, ctx)
        }
    }
    pub(super) fn from_device(
        hwnd: HWND,
        width: u32,
        height: u32,
        dev: ID3D11Device,
        ctx: ID3D11DeviceContext,
    ) -> WinResult<Self> {
        unsafe {
            #[cfg(test)]
            sample("device");
            let dx: IDXGIDevice = dev.cast()?;
            let factory: IDXGIFactory2 = dx.GetAdapter()?.GetParent()?;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: width,
                Height: height,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT | DXGI_USAGE_SHADER_INPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                ..Default::default()
            };
            let chain = factory.CreateSwapChainForComposition(&dev, &desc, None)?;
            let buffer: ID3D11Texture2D = chain.GetBuffer(0)?;
            let mut target = None;
            dev.CreateRenderTargetView(&buffer, None, Some(&mut target))?;
            let composition: IDCompositionDevice = DCompositionCreateDevice(&dx)?;
            let window = composition.CreateTargetForHwnd(hwnd, true)?;
            let visual = composition.CreateVisual()?;
            visual.SetContent(&chain)?;
            #[cfg(test)]
            sample("swapchain");
            let mut vs = None;
            let mut ps = None;
            dev.CreateVertexShader(
                include_bytes!(concat!(env!("OUT_DIR"), "/sprite-vs.bin")),
                None,
                Some(&mut vs),
            )?;
            dev.CreatePixelShader(
                include_bytes!(concat!(env!("OUT_DIR"), "/sprite-ps.bin")),
                None,
                Some(&mut ps),
            )?;
            ctx.VSSetShader(vs.as_ref(), None);
            ctx.PSSetShader(ps.as_ref(), None);
            let mut params = None;
            dev.CreateBuffer(
                &D3D11_BUFFER_DESC {
                    ByteWidth: 80,
                    BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as _,
                    Usage: D3D11_USAGE_DEFAULT,
                    ..Default::default()
                },
                None,
                Some(&mut params),
            )?;
            ctx.VSSetConstantBuffers(0, Some(std::slice::from_ref(&params)));
            ctx.PSSetConstantBuffers(0, Some(std::slice::from_ref(&params)));
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            ctx.RSSetViewports(Some(&[D3D11_VIEWPORT {
                Width: width as _,
                Height: height as _,
                MaxDepth: 1.,
                ..Default::default()
            }]));
            let mut raster = None;
            dev.CreateRasterizerState(
                &D3D11_RASTERIZER_DESC {
                    FillMode: D3D11_FILL_SOLID,
                    CullMode: D3D11_CULL_NONE,
                    DepthClipEnable: true.into(),
                    ..Default::default()
                },
                Some(&mut raster),
            )?;
            ctx.RSSetState(raster.as_ref());
            let mut blend = None;
            let rt = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_SRC_ALPHA,
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: 15,
            };
            dev.CreateBlendState(
                &D3D11_BLEND_DESC {
                    RenderTarget: [rt; 8],
                    ..Default::default()
                },
                Some(&mut blend),
            )?;
            ctx.OMSetBlendState(blend.as_ref(), None, u32::MAX);
            let mut samplers = [None, None];
            for (s, a) in samplers
                .iter_mut()
                .zip([D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_TEXTURE_ADDRESS_WRAP])
            {
                dev.CreateSamplerState(
                    &D3D11_SAMPLER_DESC {
                        Filter: D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT,
                        AddressU: a,
                        AddressV: a,
                        AddressW: a,
                        MaxAnisotropy: 1,
                        ComparisonFunc: D3D11_COMPARISON_NEVER,
                        ..Default::default()
                    },
                    Some(s),
                )?;
            }
            window.SetRoot(&visual)?;
            composition.Commit()?;
            Ok(Self {
                dev,
                ctx,
                chain,
                window,
                composition,
                _visual: visual,
                params: params.unwrap(),
                target: target.unwrap(),
                samplers,
            })
        }
    }
    fn texture(&self, w: u32, h: u32) -> WinResult<Texture> {
        unsafe {
            let mut t = None;
            let mut view = None;
            self.dev.CreateTexture2D(
                &D3D11_TEXTURE2D_DESC {
                    Width: w,
                    Height: h,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_BC3_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as _,
                    Usage: D3D11_USAGE_DYNAMIC,
                    CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as _,
                    ..Default::default()
                },
                None,
                Some(&mut t),
            )?;
            let resource = t.unwrap();
            self.dev
                .CreateShaderResourceView(&resource, None, Some(&mut view))?;
            Ok(Texture {
                resource,
                view: view.unwrap(),
                w,
                h,
            })
        }
    }
    fn upload(&self, t: &Texture, bytes: &[u8], bands: bool) -> R<()> {
        let pitch = t.w as usize * 4;
        let size = (t.w * t.h) as usize;
        if !bands && bytes.len() != size {
            return Err("BC3 size mismatch".into());
        }
        unsafe {
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            self.ctx
                .Map(&t.resource, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut map))
                .map_err(err)?;
            let dst = map.pData.cast::<u8>();
            let dst_pitch = map.RowPitch as usize;
            // Each validated band begins and ends on full rows. D3D may
            // insert padding between these rows, even on integrated GPUs.
            let write = |offset: usize, data: &[u8]| {
                if dst_pitch == pitch {
                    std::ptr::copy_nonoverlapping(data.as_ptr(), dst.add(offset), data.len());
                } else {
                    for (y, row) in data.chunks_exact(pitch).enumerate() {
                        std::ptr::copy_nonoverlapping(
                            row.as_ptr(),
                            dst.add((offset / pitch + y) * dst_pitch),
                            pitch,
                        );
                    }
                }
            };
            let result = if dst_pitch < pitch || dst.is_null() {
                Err("Invalid D3D pitch".into())
            } else if bands {
                dance::decode_bands(t.w, t.h, bytes, write)
            } else {
                write(0, bytes);
                Ok(())
            };
            self.ctx.Unmap(&t.resource, 0);
            result
        }
    }
    fn start(&self, color: [f32; 3]) {
        unsafe {
            self.ctx
                .OMSetRenderTargets(Some(&[Some(self.target.clone())]), None);
            self.ctx
                .ClearRenderTargetView(&self.target, &[color[0], color[1], color[2], 1.]);
        }
    }
    fn draw(
        &self,
        view: &ID3D11ShaderResourceView,
        quad: &[Vertex; 4],
        tint: [f32; 4],
        wrap: bool,
    ) -> R<()> {
        let data = [quad[0], quad[1], quad[2], quad[3], tint];
        unsafe {
            self.ctx
                .UpdateSubresource(&self.params, 0, None, data.as_ptr().cast(), 0, 0);
            self.ctx
                .PSSetSamplers(0, Some(std::slice::from_ref(&self.samplers[wrap as usize])));
            self.ctx
                .PSSetShaderResources(0, Some(&[Some(view.clone())]));
            self.ctx.Draw(4, 0);
        }
        Ok(())
    }
    pub(super) fn present(&self) -> WinResult<()> {
        unsafe { self.chain.Present(0, DXGI_PRESENT(0)).ok() }
    }
}

pub(super) struct Layer {
    pub path: PathBuf,
    pub w: u32,
    pub h: u32,
    pub vertices: [Vertex; 4],
    pub tint: [f32; 4],
    pub scrolling: bool,
}
pub(super) struct Plan {
    pub layers: Vec<Layer>,
    pub dance: dance::Dance,
    pub music: Option<(PathBuf, f32)>,
    pub clear: [f32; 3],
}

struct Frames {
    images: HashMap<String, Texture>,
    gpu: Device,
}
impl Frames {
    fn load(&mut self, key: &str, w: u32, h: u32, blocks: &[u8], bands: bool) -> R<()> {
        if w == 0 || h == 0 || w > 8192 || h > 8192 || w % 4 != 0 || h % 4 != 0 {
            return Err("Invalid frame dimensions".into());
        }
        if !self.images.get(key).is_some_and(|t| (t.w, t.h) == (w, h)) {
            let t = self.gpu.texture(w, h).map_err(err)?;
            self.images.insert(key.into(), t);
        }
        self.gpu.upload(&self.images[key], blocks, bands)
    }
}
impl dance::Sprites for Frames {
    const STREAM: bool = true;
    fn update_bands(&mut self, key: &str, w: u32, h: u32, blocks: &[u8]) -> R<()> {
        self.load(key, w, h, blocks, true)
    }
    fn update(&mut self, key: &str, w: i32, h: i32, blocks: &[u8]) -> R<()> {
        self.load(key, w as _, h as _, blocks, false)
    }
    fn paint_frame(&self, key: &str, verts: &[Vertex; 4]) -> R<()> {
        self.gpu.draw(&self.images[key].view, verts, [1.; 4], false)
    }
    fn release(&mut self, key: &str) {
        self.images.remove(key);
    }
}

pub(crate) struct Stage {
    pub(super) plan: Plan,
    preview: Option<Preview>,
    want_preview: bool,
    pub thumbnail: Option<eframe::egui::ColorImage>,
    backgrounds: Vec<Texture>,
    frames: Frames,
}
impl Stage {
    pub fn open(dir: &Path, hwnd: *mut std::ffi::c_void) -> R<Self> {
        if include_bytes!(concat!(env!("OUT_DIR"), "/sprite-vs.bin")).is_empty() {
            return Err("Sprite shaders unavailable in this build".into());
        }
        let plan = Scene::sprite_plan(dir)?;
        let (w, h) = crate::preferences::CURRENT.with_borrow(|p| p.canvas);
        let gpu = Device::new(HWND(hwnd), w as _, h as _).map_err(err)?;
        let mut backgrounds = vec![];
        for layer in &plan.layers {
            let bytes = crate::scene::checked_blocks(&layer.path, layer.w, layer.h)
                .ok_or("Missing original BC3 texture")?;
            let tex = gpu.texture(layer.w, layer.h).map_err(err)?;
            gpu.upload(&tex, &bytes, false)?;
            backgrounds.push(tex);
        }
        Ok(Self {
            plan,
            preview: None,
            want_preview: false,
            thumbnail: None,
            backgrounds,
            frames: Frames {
                images: HashMap::new(),
                gpu,
            },
        })
    }
    fn background(&self, time: f32) -> R<()> {
        self.frames.gpu.start(self.plan.clear);
        for (layer, t) in self.plan.layers.iter().zip(&self.backgrounds) {
            let mut q = layer.vertices;
            if layer.scrolling {
                for v in &mut q {
                    v[2] -= time / 320.;
                    v[3] -= time / 320.;
                }
            }
            self.frames
                .gpu
                .draw(&t.view, &q, layer.tint, layer.scrolling)?;
        }
        Ok(())
    }
    pub fn request_preview(&mut self, active: bool, due: bool) {
        if !active {
            self.preview = None;
            self.thumbnail = None;
        }
        self.want_preview = active && due;
    }
    pub fn render(&mut self, s: &State, out: &mut image::RgbaImage, capture: bool) -> R<()> {
        self.background(s.time)?;
        self.plan.dance.draw(&mut self.frames, s)?;
        self.plan.dance.foreground(&mut self.frames)?;
        if capture {
            self.frames.gpu.read(out).map_err(err)?;
        } else if !out.is_empty() {
            *out = image::RgbaImage::default();
        }
        if std::mem::take(&mut self.want_preview) {
            let gpu = &self.frames.gpu;
            if self.preview.is_none() {
                self.preview = Some(Preview::new(gpu).map_err(err)?);
            }
            self.thumbnail = Some(self.preview.as_ref().unwrap().capture(gpu)?);
        }
        self.frames.gpu.present().map_err(err)
    }
}
// Allocate the reduced target and readback surface only while the manager
// requests previews. The desktop frame stays on the GPU at its native size.
struct Preview {
    source: ID3D11ShaderResourceView,
    color: ID3D11Texture2D,
    target: ID3D11RenderTargetView,
    readback: ID3D11Texture2D,
    original: D3D11_VIEWPORT,
}
impl Preview {
    fn new(gpu: &Device) -> WinResult<Self> {
        unsafe {
            let back: ID3D11Texture2D = gpu.chain.GetBuffer(0)?;
            let mut source = None;
            gpu.dev
                .CreateShaderResourceView(&back, None, Some(&mut source))?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            back.GetDesc(&mut desc);
            let original = D3D11_VIEWPORT {
                Width: desc.Width as _,
                Height: desc.Height as _,
                MaxDepth: 1.,
                ..Default::default()
            };
            desc.Width = 800;
            desc.Height = 450;
            desc.Format = DXGI_FORMAT_R8G8B8A8_UNORM;
            desc.BindFlags = D3D11_BIND_RENDER_TARGET.0 as _;
            desc.MiscFlags = 0;
            let mut color = None;
            gpu.dev.CreateTexture2D(&desc, None, Some(&mut color))?;
            let color = color.unwrap();
            let mut target = None;
            gpu.dev
                .CreateRenderTargetView(&color, None, Some(&mut target))?;
            desc.BindFlags = 0;
            desc.Usage = D3D11_USAGE_STAGING;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as _;
            let mut readback = None;
            gpu.dev.CreateTexture2D(&desc, None, Some(&mut readback))?;
            Ok(Self {
                source: source.unwrap(),
                color,
                target: target.unwrap(),
                readback: readback.unwrap(),
                original,
            })
        }
    }
    fn capture(&self, gpu: &Device) -> R<eframe::egui::ColorImage> {
        use eframe::egui::{Color32, ColorImage};
        unsafe {
            let ctx = &gpu.ctx;
            ctx.OMSetRenderTargets(Some(&[Some(self.target.clone())]), None);
            ctx.RSSetViewports(Some(&[D3D11_VIEWPORT {
                Width: 800.,
                Height: 450.,
                MaxDepth: 1.,
                ..Default::default()
            }]));
            gpu.draw(
                &self.source,
                &QUAD.map(|[x, y, u, v]| [x, y, u, 1. - v]),
                [1.; 4],
                false,
            )?;
            ctx.PSSetShaderResources(0, Some(&[None]));
            ctx.OMSetRenderTargets(None, None);
            ctx.RSSetViewports(Some(&[self.original]));
            ctx.CopyResource(&self.readback, &self.color);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            let mut pixels = Vec::with_capacity(800 * 450);
            ctx.Map(&self.readback, 0, D3D11_MAP_READ, 0, Some(&mut map))
                .map_err(err)?;
            for y in 0..450 {
                let row = std::slice::from_raw_parts(
                    map.pData.cast::<u8>().add(y * map.RowPitch as usize),
                    3200,
                );
                pixels.extend(
                    row.chunks_exact(4)
                        .map(|c| Color32::from_rgb(c[0], c[1], c[2])),
                );
            }
            ctx.Unmap(&self.readback, 0);
            Ok(ColorImage::new([800, 450], pixels))
        }
    }
}

impl Device {
    // Full resolution readback for explicit personalization snapshots.
    pub(super) fn read(&self, out: &mut image::RgbaImage) -> WinResult<()> {
        unsafe {
            let src: ID3D11Texture2D = self.chain.GetBuffer(0)?;
            self.read_texture(&src, out)
        }
    }
    fn read_texture(&self, src: &ID3D11Texture2D, out: &mut image::RgbaImage) -> WinResult<()> {
        unsafe {
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            src.GetDesc(&mut desc);
            desc.BindFlags = 0;
            desc.MiscFlags = 0;
            desc.Usage = D3D11_USAGE_STAGING;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as _;
            let mut dst = None;
            self.dev.CreateTexture2D(&desc, None, Some(&mut dst))?;
            let dst = dst.unwrap();
            self.ctx.CopyResource(&dst, src);
            if out.dimensions() != (desc.Width, desc.Height) {
                *out = image::RgbaImage::new(desc.Width, desc.Height);
            }
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            self.ctx.Map(&dst, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            let stride = desc.Width as usize * 4;
            for (y, row) in out.as_mut().chunks_exact_mut(stride).enumerate() {
                let p = map.pData.cast::<u8>().add(y * map.RowPitch as usize);
                std::ptr::copy_nonoverlapping(p, row.as_mut_ptr(), stride);
            }
            self.ctx.Unmap(&dst, 0);
            Ok(())
        }
    }
}

#[cfg(test)]
fn with_stage(f: impl FnOnce(&mut Stage) -> R<()>) -> R<()> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    let dir = &crate::folders::fixtures().join("Collection/3854448174");
    unsafe {
        let hwnd = CreateWindowExW(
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
        );
        sample("start");
        let result = Stage::open(dir, hwnd).and_then(|mut stage| f(&mut stage));
        DestroyWindow(hwnd);
        result
    }
}
#[test]
#[ignore = "private interactive wallpaper, D3D11"]
fn sprite_memory() -> R<()> {
    with_stage(|stage| {
        sample("loaded");
        let mut out = image::RgbaImage::default();
        let mut s = State {
            dt: 1. / 15.,
            ..Default::default()
        };
        let frames = std::env::var("CAERASCAPE_PROFILE_FRAMES")
            .ok()
            .and_then(|n| n.parse::<usize>().ok())
            .unwrap_or(600);
        for i in 0..frames {
            s.time = i as f32 * s.dt;
            s.down = i % 90 == 60;
            s.spectrum = [[0.6; 128]; 2];
            stage.render(&s, &mut out, false)?;
            assert!(out.is_empty());
            assert!(stage.frames.images.len() <= 5);
            if i % (frames / 10).max(1) == 0 || i + 1 == frames {
                sample(&format!("frame {i}"));
            }
        }
        Ok(())
    })
}

// Replay the same director choices to both pipelines, including randomized
// actions. Comparing two independent directors would compare different poses.
#[cfg(test)]
struct Pair<'a>(&'a mut Frames, &'a mut Gpu);
#[cfg(test)]
impl dance::Sprites for Pair<'_> {
    const STREAM: bool = true;
    fn update_bands(&mut self, key: &str, w: u32, h: u32, data: &[u8]) -> R<()> {
        self.0.update_bands(key, w, h, data)?;
        let mut decoded = Vec::with_capacity((w * h) as usize);
        dance::decode_bands(w, h, data, |_, band| decoded.extend_from_slice(band))?;
        self.1.update(key, w as _, h as _, &decoded)
    }
    fn update(&mut self, key: &str, w: i32, h: i32, data: &[u8]) -> R<()> {
        self.0.update(key, w, h, data)?;
        self.1.update(key, w, h, data)
    }
    fn paint_frame(&self, key: &str, verts: &[Vertex; 4]) -> R<()> {
        self.0.paint_frame(key, verts)?;
        self.1.paint_frame(key, verts)
    }
    fn release(&mut self, key: &str) {
        self.0.release(key);
        self.1.release(key);
    }
}

#[test]
#[ignore = "compare D3D11 and OpenGL with the same private assets"]
fn sprite_pixels() -> R<()> {
    with_stage(|stage| {
        let dir = &crate::folders::fixtures().join("Collection/3854448174");
        let mut g = Gpu::open()?;
        let mut scene = Scene::open(&mut g, dir)?;
        scene.dance = None;
        let mut a = image::RgbaImage::default();
        let mut b = image::RgbaImage::default();
        for i in 0..181 {
            let t = i as f32 / 15.;
            stage.background(t)?;
            scene.draw(
                &mut g,
                &State {
                    time: t,
                    ..Default::default()
                },
            )?;
            if i > 0 {
                let mut pair = Pair(&mut stage.frames, &mut g);
                let state = State {
                    time: t,
                    dt: 1. / 15.,
                    mouse: [0.5, 0.52],
                    down: i == 60,
                    spectrum: [[0.6; 128]; 2],
                    ..Default::default()
                };
                stage.plan.dance.draw(&mut pair, &state)?;
                stage.plan.dance.foreground(&mut pair)?;
            }
            if i % 15 != 0 {
                continue;
            }
            stage.frames.gpu.read(&mut a).map_err(err)?;
            g.read(&mut b, None)?;
            if i == 0 {
                let thumb = Preview::new(&stage.frames.gpu)
                    .map_err(err)?
                    .capture(&stage.frames.gpu)?;
                let mut error = 0u64;
                for (idx, pixel) in thumb.pixels.iter().enumerate() {
                    let x = ((idx % 800) * 2 + 1) * a.width() as usize / 1600;
                    let y = ((idx / 800) * 2 + 1) * a.height() as usize / 900;
                    let c = a.get_pixel(x as _, y as _);
                    for k in 0..3 {
                        error += pixel[k].abs_diff(c[2 - k]) as u64;
                    }
                }
                assert!(error < 800 * 450 * 3 * 8, "misaligned preview");
            }
            let mut delta = 0u64;
            let mut worst = 0u8;
            for (x, y) in a.iter().zip(b.iter()) {
                let d = x.abs_diff(*y);
                worst = worst.max(d);
                delta += d as u64;
            }
            println!(
                "frame {i} mean delta {} max {worst}",
                delta as f64 / a.len() as f64
            );
            assert!(delta < a.len() as u64 / 4 && worst <= 4);
        }
        Ok(())
    })
}
