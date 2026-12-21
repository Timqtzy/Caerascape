//! The renderer owns this bridge on its WGL thread. DXGI presents the same
//! renderbuffer that OpenGL writes while holding the interop lock.
use glow::{self as gl, HasContext};
use std::ffi::c_void;
use windows::{
    Win32::{
        Foundation::HWND,
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_HARDWARE,
            Direct3D11::*,
            DirectComposition::*,
            Dxgi::{Common::*, *},
        },
    },
    core::Interface,
};
use windows_sys::Win32::Graphics::OpenGL::wglGetProcAddress;
type Handle = *mut c_void;
type Open = unsafe extern "system" fn(Handle) -> Handle;
type Close = unsafe extern "system" fn(Handle) -> i32;
type Register = unsafe extern "system" fn(Handle, Handle, u32, u32, u32) -> Handle;
type Unregister = unsafe extern "system" fn(Handle, Handle) -> i32;
type Lock = unsafe extern "system" fn(Handle, i32, *const Handle) -> i32;

struct Shared {
    device: Handle,
    object: Handle,
    close: Close,
    unregister: Unregister,
    lock: Lock,
    unlock: Lock,
}
impl Drop for Shared {
    fn drop(&mut self) {
        unsafe {
            if !self.object.is_null() {
                (self.unregister)(self.device, self.object);
            }
            (self.close)(self.device);
        }
    }
}

pub(super) struct Presenter {
    shared: Shared,
    fb: gl::Framebuffer,
    _color: gl::Renderbuffer,
    _buffer: ID3D11Texture2D,
    chain: IDXGISwapChain1,
    _target: IDCompositionTarget,
    _visual: IDCompositionVisual,
    _composition: IDCompositionDevice,
    _device: ID3D11Device,
    flip: bool,
}

impl Presenter {
    pub(super) fn new(
        gl: &gl::Context,
        hwnd: Handle,
        w: i32,
        h: i32,
        flip: bool,
    ) -> Result<Self, String> {
        unsafe {
            macro_rules! entry {
                ($name:literal,$ty:ty) => {{
                    let p = wglGetProcAddress(concat!($name, "\0").as_ptr()).ok_or($name)?;
                    if p as usize <= 3 || p as usize == usize::MAX {
                        return Err($name.into());
                    }
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(p)
                }};
            }
            let open = entry!("wglDXOpenDeviceNV", Open);
            let close = entry!("wglDXCloseDeviceNV", Close);
            let register = entry!("wglDXRegisterObjectNV", Register);
            let unregister = entry!("wglDXUnregisterObjectNV", Unregister);
            let lock = entry!("wglDXLockObjectsNV", Lock);
            let unlock = entry!("wglDXUnlockObjectsNV", Lock);
            let mut dev = None;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                Default::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut dev),
                None,
                None,
            )
            .map_err(super::err)?;
            let dev = dev.ok_or("No hardware device")?;
            let dx: IDXGIDevice = dev.cast().map_err(super::err)?;
            let factory: IDXGIFactory2 = dx
                .GetAdapter()
                .map_err(super::err)?
                .GetParent()
                .map_err(super::err)?;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: w as u32,
                Height: h as u32,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                ..Default::default()
            };
            let chain = factory
                .CreateSwapChainForComposition(&dev, &desc, None)
                .map_err(super::err)?;
            let buffer: ID3D11Texture2D = chain.GetBuffer(0).map_err(super::err)?;
            let composition: IDCompositionDevice =
                DCompositionCreateDevice(&dx).map_err(super::err)?;
            let target = composition
                .CreateTargetForHwnd(HWND(hwnd), true)
                .map_err(super::err)?;
            let visual = composition.CreateVisual().map_err(super::err)?;
            visual.SetContent(&chain).map_err(super::err)?;
            let device = open(dev.as_raw());
            if device.is_null() {
                return Err("WGL/D3D adapter mismatch".into());
            }
            let mut shared = Shared {
                device,
                object: std::ptr::null_mut(),
                close,
                unregister,
                lock,
                unlock,
            };
            let color = gl.create_renderbuffer()?;
            shared.object = register(device, buffer.as_raw(), color.0.get(), gl::RENDERBUFFER, 2);
            if shared.object.is_null() {
                gl.delete_renderbuffer(color);
                return Err(format!("DX register: {}", std::io::Error::last_os_error()));
            }
            let fb = gl.create_framebuffer()?;
            target.SetRoot(&visual).map_err(super::err)?;
            composition.Commit().map_err(super::err)?;
            Ok(Self {
                shared,
                fb,
                _color: color,
                _buffer: buffer,
                chain,
                _target: target,
                _visual: visual,
                _composition: composition,
                _device: dev,
                flip,
            })
        }
    }
    pub(super) fn draw(&self, gl: &gl::Context, src: super::gpu::Tex) -> Result<(), String> {
        unsafe {
            let s = &self.shared;
            if (s.lock)(s.device, 1, &s.object) == 0 {
                return Err("GPU surface lock failed".into());
            }
            gl.bind_framebuffer(gl::DRAW_FRAMEBUFFER, Some(self.fb));
            gl.framebuffer_renderbuffer(
                gl::DRAW_FRAMEBUFFER,
                gl::COLOR_ATTACHMENT0,
                gl::RENDERBUFFER,
                Some(self._color),
            );
            let valid =
                gl.check_framebuffer_status(gl::DRAW_FRAMEBUFFER) == gl::FRAMEBUFFER_COMPLETE;
            if valid {
                gl.bind_framebuffer(gl::READ_FRAMEBUFFER, src.fb);
                let (x, end) = if self.flip { (src.w, 0) } else { (0, src.w) };
                gl.blit_framebuffer(
                    0,
                    0,
                    src.w,
                    src.h,
                    x,
                    src.h,
                    end,
                    0,
                    gl::COLOR_BUFFER_BIT,
                    gl::NEAREST,
                );
            }
            gl.bind_framebuffer(gl::FRAMEBUFFER, src.fb);
            if (s.unlock)(s.device, 1, &s.object) == 0 || !valid {
                return Err("Invalid shared GPU surface".into());
            }
            self.chain
                .Present(0, DXGI_PRESENT(0))
                .ok()
                .map_err(super::err)
        }
    }
}
