//! Immediate D3D11 backend. Scene textures keep GL's row order throughout
//! all passes. The presentation quad alone converts to desktop coordinates.
use super::*;
use std::cell::{Cell, RefCell};
use windows::core::s;

include!(concat!(env!("OUT_DIR"), "/dx_pack.rs"));

type Fields = HashMap<String, (usize, usize, String)>;
pub(crate) struct Program {
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    layout: ID3D11InputLayout,
    tinted: bool,
    fields: Fields,
    textures: Vec<usize>,
    constants: Option<ID3D11Buffer>,
    scratch: RefCell<Vec<[f32; 4]>>,
}
impl Program {
    pub fn uses_texture(&self, i: usize) -> bool {
        self.textures.contains(&i) || self.fields.contains_key(&format!("g_Texture{i}Resolution"))
    }
    pub fn audio(&self) -> bool {
        self.fields.keys().any(|k| k.contains("AudioSpectrum"))
    }
}
struct Image {
    tex: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
    rt: Option<ID3D11RenderTargetView>,
    repeat: bool,
}
pub(crate) struct Pipeline {
    images: RefCell<HashMap<glow::Texture, Image>>,
    next: Cell<u32>,
    blend: [Option<ID3D11BlendState>; 5],
    tinted_mesh: RefCell<Vec<[f32; 8]>>,
    vertices: RefCell<Option<(ID3D11Buffer, usize)>>,
    indices: RefCell<Option<(ID3D11Buffer, usize)>>,
    failure: RefCell<Option<String>>,
    device: Device,
}
fn buffer(dev: &ID3D11Device, bytes: usize, kind: D3D11_BIND_FLAG) -> WinResult<ID3D11Buffer> {
    let mut out = None;
    unsafe {
        dev.CreateBuffer(
            &D3D11_BUFFER_DESC {
                ByteWidth: bytes.try_into().map_err(|_| {
                    windows::core::Error::from_hresult(windows::Win32::Foundation::E_INVALIDARG)
                })?,
                BindFlags: kind.0 as _,
                Usage: D3D11_USAGE_DEFAULT,
                ..Default::default()
            },
            None,
            Some(&mut out),
        )?
    };
    Ok(out.unwrap())
}
impl Pipeline {
    pub fn new(hwnd: *mut std::ffi::c_void, w: i32, h: i32) -> R<Self> {
        let device = Device::new(HWND(hwnd), w as _, h as _).map_err(err)?;
        let mut blend = Default::default();
        let modes = [
            (D3D11_BLEND_SRC_ALPHA, D3D11_BLEND_INV_SRC_ALPHA),
            (D3D11_BLEND_SRC_ALPHA, D3D11_BLEND_ONE),
            (D3D11_BLEND_DEST_COLOR, D3D11_BLEND_INV_SRC_ALPHA),
            (D3D11_BLEND_ONE, D3D11_BLEND_INV_SRC_COLOR),
        ];
        let blend: &mut [Option<ID3D11BlendState>; 5] = &mut blend;
        for (i, (src, dst)) in modes.into_iter().enumerate() {
            let rt = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: src,
                DestBlend: dst,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: 15,
            };
            unsafe {
                device
                    .dev
                    .CreateBlendState(
                        &D3D11_BLEND_DESC {
                            RenderTarget: [rt; 8],
                            ..Default::default()
                        },
                        Some(&mut blend[i + 1]),
                    )
                    .map_err(err)?;
            }
        }
        Ok(Self {
            device,
            blend: blend.clone(),
            images: Default::default(),
            next: Cell::new(1),
            tinted_mesh: Default::default(),
            vertices: Default::default(),
            indices: Default::default(),
            failure: Default::default(),
        })
    }
    pub fn program(&self, v: &str, f: &str) -> R<Program> {
        let key = gpu::source_key(v, f);
        let data = packed(&key).ok_or_else(|| format!("Unprepared shader {key}"))?;
        let word = |i| u32::from_le_bytes(data[i..i + 4].try_into().unwrap()) as usize;
        let (meta, code) = data
            .get(8..)
            .ok_or("Short shader header")?
            .split_at_checked(word(0))
            .ok_or("Short metadata")?;
        let (a, b) = code.split_at_checked(word(4)).ok_or("Short shader")?;
        let (fields, textures, tint): (Fields, Vec<usize>, bool) =
            serde_json::from_slice(meta).map_err(err)?;
        if textures.iter().any(|&i| i >= 16)
            || fields
                .values()
                .any(|&(i, n, _)| n == 0 || i.saturating_add(n) > 4096)
        {
            return Err("Shader exceeds D3D11 limits".into());
        }
        let n = fields
            .values()
            .map(|(i, size, _)| i + size)
            .max()
            .unwrap_or(0);
        let dev = &self.device.dev;
        let mut vs = None;
        let mut ps = None;
        let mut layout = None;
        let inputs = [0, 1, 2].map(|i| D3D11_INPUT_ELEMENT_DESC {
            SemanticName: s!("TEXCOORD"),
            SemanticIndex: i,
            Format: if i == 2 {
                DXGI_FORMAT_R32G32B32A32_FLOAT
            } else {
                DXGI_FORMAT_R32G32_FLOAT
            },
            AlignedByteOffset: i * 8,
            ..Default::default()
        });
        unsafe {
            dev.CreateVertexShader(a, None, Some(&mut vs))
                .map_err(err)?;
            dev.CreatePixelShader(b, None, Some(&mut ps)).map_err(err)?;
            dev.CreateInputLayout(&inputs[..if tint { 3 } else { 2 }], a, Some(&mut layout))
                .map_err(err)?;
        }
        let constants = if n > 0 {
            Some(buffer(dev, n * 16, D3D11_BIND_CONSTANT_BUFFER).map_err(err)?)
        } else {
            None
        };
        Ok(Program {
            tinted: tint,
            vs: vs.unwrap(),
            ps: ps.unwrap(),
            layout: layout.unwrap(),
            fields,
            textures,
            constants,
            scratch: RefCell::new(vec![[0.; 4]; n]),
        })
    }
    pub fn alloc(&self, w: i32, h: i32, repeat: bool, target: bool, bc: bool) -> R<Tex> {
        if !(1..=8192).contains(&w) || !(1..=8192).contains(&h) || bc && (w % 4 != 0 || h % 4 != 0)
        {
            return Err("Invalid texture dimensions".into());
        }

        let mut tex = None;
        let mut view = None;
        let mut rt = None;
        let dev = &self.device.dev;
        let mut desc = D3D11_TEXTURE2D_DESC {
            Width: w as _,
            Height: h as _,
            MipLevels: 1,
            ArraySize: 1,
            Format: if bc {
                DXGI_FORMAT_BC3_UNORM
            } else {
                DXGI_FORMAT_R8G8B8A8_UNORM
            },
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BindFlags: (D3D11_BIND_SHADER_RESOURCE.0
                | if target {
                    D3D11_BIND_RENDER_TARGET.0
                } else {
                    0
                }) as _,
            MiscFlags: if w * h >= 512 * 512 && !bc {
                D3D11_RESOURCE_MISC_SHARED.0 as _
            } else {
                0
            },
            Usage: D3D11_USAGE_DEFAULT,
            ..Default::default()
        };
        unsafe {
            // On UMA a shareable allocation avoids a second CPU copy. No
            // handles are exported. Some drivers only accept ordinary textures.
            if let Err(e) = dev.CreateTexture2D(&desc, None, Some(&mut tex)) {
                if desc.MiscFlags == 0 {
                    return Err(err(e));
                }
                desc.MiscFlags = 0;
                dev.CreateTexture2D(&desc, None, Some(&mut tex))
                    .map_err(err)?;
            }
        }
        let tex = tex.unwrap();
        unsafe {
            dev.CreateShaderResourceView(&tex, None, Some(&mut view))
                .map_err(err)?;
            if target {
                dev.CreateRenderTargetView(&tex, None, Some(&mut rt))
                    .map_err(err)?;
                self.device
                    .ctx
                    .ClearRenderTargetView(rt.as_ref().unwrap(), &[0.; 4]);
            }
        }
        // Tex is a copyable opaque name. COM references live exclusively in the arena.
        let id = glow::NativeTexture(
            std::num::NonZeroU32::new(self.next.get()).ok_or("Texture IDs exhausted")?,
        );
        self.next.set(self.next.get().wrapping_add(1));
        self.images.borrow_mut().insert(
            id,
            Image {
                tex,
                view: view.unwrap(),
                rt,
                repeat,
            },
        );
        Ok(Tex {
            id,
            w,
            h,
            atlas: Default::default(),
            fb: None,
            #[cfg(test)]
            bytes_per_pixel: if bc { 1 } else { 4 },
        })
    }
    #[cfg(test)]
    pub fn image_count(&self) -> usize {
        self.images.borrow().len()
    }
    pub fn free(&self, t: Tex) {
        self.images.borrow_mut().remove(&t.id);
    }
    pub fn upload(&self, t: Tex, bc: bool, mut fill: impl FnMut(&mut [u8]) -> R<()>) -> R<()> {
        let images = self.images.borrow();
        let image = &images[&t.id];
        let stride = t.w as usize * 4;
        let rows = t.h as usize / if bc { 4 } else { 1 };
        let mut map = D3D11_MAPPED_SUBRESOURCE::default();
        let ctx = &self.device.ctx;
        // Use a bounded upload window. Mapping the destination keeps a
        // full CPU-visible mirror of each 4K layer on some UMA drivers.
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        let mut upload = None;
        let block = if bc { 4 } else { 1 };
        unsafe {
            image.tex.GetDesc(&mut desc);
            if desc.Width != t.w as u32
                || desc.Height != t.h as u32
                || bc != (desc.Format == DXGI_FORMAT_BC3_UNORM)
            {
                return Err("Invalid texture update".into());
            }
            desc.Height = 64.min(rows) as u32 * block;
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.MiscFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_WRITE.0 as _;
            self.device
                .dev
                .CreateTexture2D(&desc, None, Some(&mut upload))
                .map_err(err)?;
        }
        let upload = upload.unwrap();
        let mut strip = vec![0; stride * 64.min(rows)];
        for y in (0..rows).step_by(64) {
            let n = 64.min(rows - y);
            let bytes = &mut strip[..stride * n];
            fill(bytes)?;
            unsafe {
                ctx.Map(&upload, 0, D3D11_MAP_WRITE, 0, Some(&mut map))
                    .map_err(err)?;
                if map.pData.is_null() || (map.RowPitch as usize) < stride {
                    ctx.Unmap(&upload, 0);
                    return Err("Bad D3D row pitch".into());
                }
                for (j, row) in bytes.chunks_exact(stride).enumerate() {
                    std::ptr::copy_nonoverlapping(
                        row.as_ptr(),
                        map.pData.cast::<u8>().add(j * map.RowPitch as usize),
                        stride,
                    );
                }
                ctx.Unmap(&upload, 0);
                ctx.CopySubresourceRegion(
                    &image.tex,
                    0,
                    0,
                    y as u32 * block,
                    0,
                    &upload,
                    0,
                    Some(&D3D11_BOX {
                        right: t.w as _,
                        bottom: n as u32 * block,
                        back: 1,
                        ..Default::default()
                    }),
                );
            }
        }
        Ok(())
    }
    pub fn put(&self, t: Tex, bc: bool, mut bytes: &[u8]) -> R<()> {
        if bytes.len() != t.w as usize * t.h as usize * if bc { 1 } else { 4 } {
            return Err("Texture size mismatch".into());
        }
        self.upload(t, bc, |dst| {
            let (a, b) = bytes.split_at(dst.len());
            dst.copy_from_slice(a);
            bytes = b;
            Ok(())
        })
    }
    pub fn clear(&self, t: Tex, color: [f32; 3]) {
        unsafe {
            self.device.ctx.ClearRenderTargetView(
                self.images.borrow()[&t.id].rt.as_ref().unwrap(),
                &[color[0], color[1], color[2], 1.],
            )
        }
    }
    pub fn copy(&self, src: Tex, dst: Tex) {
        let images = self.images.borrow();
        unsafe {
            self.device
                .ctx
                .CopyResource(&images[&dst.id].tex, &images[&src.id].tex)
        }
    }
    fn stream(
        &self,
        slot: &RefCell<Option<(ID3D11Buffer, usize)>>,
        bytes: &[u8],
        kind: D3D11_BIND_FLAG,
    ) -> WinResult<ID3D11Buffer> {
        let mut current = slot.borrow_mut();
        if current.as_ref().is_none_or(|(_, n)| *n < bytes.len()) {
            let n = bytes.len().next_power_of_two().max(256);
            *current = Some((buffer(&self.device.dev, n, kind)?, n));
        }
        let buf = &current.as_ref().unwrap().0;
        // Update only the populated prefix of the power-of-two stream.
        if !bytes.is_empty() {
            let region = D3D11_BOX {
                right: bytes.len() as _,
                bottom: 1,
                back: 1,
                ..Default::default()
            };
            unsafe {
                self.device.ctx.UpdateSubresource(
                    buf,
                    0,
                    Some(&region),
                    bytes.as_ptr().cast(),
                    0,
                    0,
                );
            }
        }
        Ok(buf.clone())
    }
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        p: &Program,
        inputs: &[Tex],
        dest: Option<Tex>,
        screen: Tex,
        verts: &[Vertex],
        idx: &[u16],
        sprites: Option<&[[f32; 8]]>,
        blend: u8,
        tint: [f32; 4],
        params: Option<(&Params, &State)>,
    ) {
        if let Err(e) = self.submit(
            p, inputs, dest, screen, verts, idx, sprites, blend, tint, params,
        ) {
            *self.failure.borrow_mut() = Some(e.to_string());
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn submit(
        &self,
        p: &Program,
        inputs: &[Tex],
        dest: Option<Tex>,
        screen: Tex,
        verts: &[Vertex],
        idx: &[u16],
        sprites: Option<&[[f32; 8]]>,
        blend: u8,
        tint: [f32; 4],
        params: Option<(&Params, &State)>,
    ) -> WinResult<()> {
        let images = self.images.borrow();
        let ctx = &self.device.ctx;
        let output = dest
            .map(|t| images[&t.id].rt.as_ref().unwrap())
            .unwrap_or(&self.device.target);
        let dest = dest.unwrap_or(screen);
        let mut views: [Option<ID3D11ShaderResourceView>; 16] = Default::default();
        let mut samplers: [Option<ID3D11SamplerState>; 16] = Default::default();
        let mut count = 0;
        for &i in &p.textures {
            if let Some(t) = inputs.get(i) {
                let image = &images[&t.id];
                views[i] = Some(image.view.clone());
                samplers[i] = self.device.samplers[image.repeat as usize].clone();
                count = count.max(i + 1);
            }
        }
        if let Some(buf) = &p.constants {
            let mut fields = p.scratch.borrow_mut();
            for (k, (i, size, ty)) in &p.fields {
                let i = *i;
                let slot = gpu::texture_index(k);
                let tex = inputs.get(slot).or(inputs.first()).unwrap_or(&screen);
                if k == "tint" {
                    fields[i] = tint;
                    continue;
                }
                let Some((params, s)) = params else {
                    continue;
                };
                let data: &[f32] = match k.as_str() {
                    "g_TexelSize" => &[1. / dest.w as f32, 1. / dest.h as f32],
                    "g_Time" => &[s.time],
                    "g_Frametime" => &[s.dt],
                    "g_PointerPosition" => &s.mouse,
                    "g_PointerPositionLast" => &s.prev,
                    "g_PointerState" => &[s.down as u8 as f32, 0., s.down as u8 as f32, 0.],
                    "g_Screen" => &[
                        screen.w as f32,
                        screen.h as f32,
                        1. / screen.w as f32,
                        1. / screen.h as f32,
                    ],
                    _ if k.contains("AudioSpectrum") => {
                        for j in 0..*size {
                            fields[i + j][0] =
                                s.channel_band(usize::from(k.contains("Right")), j, *size);
                        }
                        continue;
                    }
                    _ if k.starts_with("g_Texture") && k.contains("Resolution") => {
                        &[tex.w as f32, tex.h as f32, tex.w as f32, tex.h as f32]
                    }
                    _ => match params.get(k) {
                        Some(data) => data,
                        None => continue,
                    },
                };
                let n = data.len().min(4);
                fields[i] = [0.; 4];
                fields[i][..n].copy_from_slice(&data[..n]);
                if ty == "int" || ty == "bool" {
                    fields[i][0] = f32::from_bits(fields[i][0] as i32 as u32);
                }
            }
            // Scratch and constant buffer always have the same size.
            unsafe {
                ctx.UpdateSubresource(buf, 0, None, fields.as_ptr().cast(), 0, 0);
                ctx.VSSetConstantBuffers(0, Some(std::slice::from_ref(&p.constants)));
                ctx.PSSetConstantBuffers(0, Some(std::slice::from_ref(&p.constants)));
            }
        }
        let mut packed = [[0f32; 8]; 4];
        let (bytes, stride, n): (&[u8], u32, usize) = if let Some(batch) = sprites {
            (bytemuck::cast_slice(batch), 32, batch.len())
        } else if p.tinted {
            let mut dynamic = self.tinted_mesh.borrow_mut();
            let data = if verts.len() <= 4 {
                &mut packed[..verts.len()]
            } else {
                dynamic.resize(verts.len(), [0.; 8]);
                &mut dynamic[..]
            };
            for (row, v) in data.iter_mut().zip(verts) {
                row[..4].copy_from_slice(v);
                row[4..].copy_from_slice(&tint);
            }
            let vb = self.stream(
                &self.vertices,
                bytemuck::cast_slice(data),
                D3D11_BIND_VERTEX_BUFFER,
            )?;
            unsafe {
                ctx.IASetVertexBuffers(0, 1, Some(&Some(vb)), Some(&32), Some(&0));
            }
            (&[], 32, verts.len())
        } else {
            (bytemuck::cast_slice(verts), 16, verts.len())
        };
        unsafe {
            if !bytes.is_empty() {
                let vb = self.stream(&self.vertices, bytes, D3D11_BIND_VERTEX_BUFFER)?;
                ctx.IASetVertexBuffers(0, 1, Some(&Some(vb)), Some(&stride), Some(&0));
            }
            ctx.IASetInputLayout(&p.layout);
            ctx.IASetPrimitiveTopology(if idx.is_empty() && sprites.is_none() {
                D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP
            } else {
                D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST
            });
            ctx.VSSetShader(&p.vs, None);
            ctx.PSSetShader(&p.ps, None);
            ctx.OMSetRenderTargets(Some(&[Some(output.clone())]), None);
            ctx.RSSetViewports(Some(&[D3D11_VIEWPORT {
                Width: dest.w as _,
                Height: dest.h as _,
                MaxDepth: 1.,
                ..Default::default()
            }]));
            ctx.OMSetBlendState(
                self.blend
                    .get(blend as usize)
                    .unwrap_or(&self.blend[1])
                    .as_ref(),
                None,
                u32::MAX,
            );
            if blend == 0 {
                ctx.ClearRenderTargetView(output, &[0.; 4]);
            }
            if count > 0 {
                ctx.PSSetShaderResources(0, Some(&views[..count]));
                ctx.PSSetSamplers(0, Some(&samplers[..count]));
                ctx.VSSetShaderResources(0, Some(&views[..count]));
                ctx.VSSetSamplers(0, Some(&samplers[..count]));
            }
            if idx.is_empty() {
                ctx.Draw(n as _, 0);
            } else {
                let ib = self.stream(
                    &self.indices,
                    bytemuck::cast_slice(idx),
                    D3D11_BIND_INDEX_BUFFER,
                )?;
                ctx.IASetIndexBuffer(&ib, DXGI_FORMAT_R16_UINT, 0);
                ctx.DrawIndexed(idx.len() as _, 0, 0);
            }
            if count > 0 {
                views[..count].fill(None);
                ctx.PSSetShaderResources(0, Some(&views[..count]));
                ctx.VSSetShaderResources(0, Some(&views[..count]));
            }
        }
        Ok(())
    }
    pub fn finish(
        &self,
        p: &Program,
        screen: Tex,
        out: &mut image::RgbaImage,
        capture: bool,
    ) -> R<()> {
        let quad = QUAD.map(|[x, y, u, v]| [x, y, u, 1. - v]);
        self.draw(
            p,
            &[screen],
            None,
            screen,
            &quad,
            &[],
            None,
            0,
            [1.; 4],
            None,
        );
        if let Some(e) = self.failure.take() {
            return Err(e);
        }
        if capture {
            self.device.read(out).map_err(err)?;
        } else if !out.is_empty() {
            *out = Default::default();
        }
        self.device.present().map_err(err)?;
        Ok(())
    }
    pub fn thumbnail(&self, p: &Program, screen: Tex, target: Tex) -> R<eframe::egui::ColorImage> {
        let quad = QUAD.map(|[x, y, u, v]| [x, y, u, 1. - v]);
        self.draw(
            p,
            &[screen],
            Some(target),
            screen,
            &quad,
            &[],
            None,
            0,
            [1.; 4],
            None,
        );
        let images = self.images.borrow();
        let src = &images[&target.id].tex;
        let mut pixels = image::RgbaImage::default();
        self.device.read_texture(src, &mut pixels).map_err(err)?;
        Ok(eframe::egui::ColorImage::from_rgba_unmultiplied(
            [800, 450],
            &pixels,
        ))
    }
}
