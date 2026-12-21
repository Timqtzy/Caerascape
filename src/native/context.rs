// Each display owns its context and GPU resources on the playback thread.
#[cfg(windows)]
mod platform {
    use std::{ffi::CString, ptr::null_mut};
    use windows_sys::Win32::{
        Foundation::HWND,
        Graphics::{
            Gdi::{GetDC, HDC, ReleaseDC},
            OpenGL::*,
        },
        System::LibraryLoader::*,
        UI::WindowsAndMessaging::*,
    };
    struct Desktop {
        hwnd: HWND,
        dc: HDC,
        width: i32,
        height: i32,
        flip: bool,
        cover: bool,
        smooth: bool,
        scheme: [u8; 3],
    }
    pub struct Surface(HWND, HDC, HGLRC, Option<Desktop>);
    impl Surface {
        pub fn open() -> Result<(Self, glow::Context), String> {
            unsafe {
                let window = CreateWindowExW(
                    0,
                    windows_sys::w!("STATIC"),
                    windows_sys::w!("Caerascape GPU"),
                    WS_POPUP,
                    0,
                    0,
                    1,
                    1,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    null_mut(),
                );
                if window.is_null() {
                    return Err("Cannot create OpenGL host".into());
                }
                let dc = GetDC(window);
                let mut surface = Self(window, dc, null_mut(), None);
                let format = PIXELFORMATDESCRIPTOR {
                    nSize: std::mem::size_of::<PIXELFORMATDESCRIPTOR>() as u16,
                    nVersion: 1,
                    dwFlags: PFD_DRAW_TO_WINDOW | PFD_SUPPORT_OPENGL | PFD_DOUBLEBUFFER,
                    iPixelType: PFD_TYPE_RGBA,
                    cColorBits: 32,
                    cAlphaBits: 8,
                    ..Default::default()
                };
                let n = ChoosePixelFormat(dc, &format);
                if n == 0 || SetPixelFormat(dc, n, &format) == 0 {
                    return Err("Missing OpenGL pixel format".into());
                }
                surface.2 = wglCreateContext(dc);
                if surface.2.is_null() || wglMakeCurrent(dc, surface.2) == 0 {
                    return Err("Unable to activate desktop OpenGL".into());
                }
                let dll = GetModuleHandleW(windows_sys::w!("opengl32.dll"));
                let gl = glow::Context::from_loader_function(|name| {
                    let key = CString::new(name).unwrap();
                    let p = key.as_ptr().cast();
                    wglGetProcAddress(p)
                        .or_else(|| GetProcAddress(dll, p))
                        .map_or(std::ptr::null(), |f| f as *const _)
                });
                Ok((surface, gl))
            }
        }
    }
    impl Surface {
        // Keep the offscreen DC available in case the desktop is recreated.
        pub fn attach(&mut self, hwnd: HWND, settings: &crate::Settings) -> bool {
            unsafe {
                let mut bounds = windows_sys::Win32::Foundation::RECT::default();
                if GetClientRect(hwnd, &mut bounds) == 0 || bounds.right <= 0 || bounds.bottom <= 0
                {
                    return false;
                }
                let dc = GetDC(hwnd);
                if dc.is_null() {
                    return false;
                }
                let fmt = GetPixelFormat(self.1);
                let mut p = PIXELFORMATDESCRIPTOR::default();
                let old = GetPixelFormat(dc);
                if fmt > 0
                    && (old == fmt
                        || (old == 0
                            && DescribePixelFormat(dc, fmt, size_of_val(&p) as _, &mut p) != 0
                            && SetPixelFormat(dc, fmt, &p) != 0))
                    && wglMakeCurrent(dc, self.2) != 0
                {
                    self.3 = Some(Desktop {
                        hwnd,
                        dc,
                        width: bounds.right,
                        height: bounds.bottom,
                        flip: settings.flip,
                        cover: settings.cover,
                        smooth: settings.options.smooth,
                        scheme: settings.scheme,
                    });
                    return true;
                }
                ReleaseDC(hwnd, dc);
                wglMakeCurrent(self.1, self.2);
                false
            }
        }
        pub fn attached(&self) -> bool {
            self.3.is_some()
        }
        pub fn present(&mut self, gl: &glow::Context, screen: super::super::gpu::Tex) -> bool {
            use glow::HasContext;
            let Some(dst) = self.3.as_ref() else {
                return false;
            };
            unsafe {
                let (w, h) = (screen.w, screen.h);
                let (sx, sy) = (dst.width as f32 / w as f32, dst.height as f32 / h as f32);
                let scale = if dst.cover { sx.max(sy) } else { sx.min(sy) };
                let (dw, dh) = (
                    (w as f32 * scale).round() as i32,
                    (h as f32 * scale).round() as i32,
                );
                let left = (dst.width - dw) / 2;
                let top = (dst.height - dh) / 2;
                let bottom = dst.height - top - dh;
                let (x, right) = if dst.flip {
                    (left + dw, left)
                } else {
                    (left, left + dw)
                };
                gl.bind_framebuffer(glow::READ_FRAMEBUFFER, screen.fb);
                gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, None);
                if dw < dst.width || dh < dst.height {
                    let [r, g, b] = dst.scheme.map(|v| v as f32 / 255.);
                    gl.clear_color(r, g, b, 1.);
                    gl.clear(glow::COLOR_BUFFER_BIT);
                }
                let filter = if dst.smooth && (dw, dh) != (w, h) {
                    glow::LINEAR
                } else {
                    glow::NEAREST
                };
                gl.blit_framebuffer(
                    0,
                    0,
                    w,
                    h,
                    x,
                    bottom,
                    right,
                    bottom + dh,
                    glow::COLOR_BUFFER_BIT,
                    filter,
                );
                gl.bind_framebuffer(glow::FRAMEBUFFER, screen.fb);
                if SwapBuffers(dst.dc) != 0 {
                    return true;
                }
                wglMakeCurrent(self.1, self.2);
                ReleaseDC(dst.hwnd, dst.dc);
                self.3 = None;
                false
            }
        }
    }
    impl Drop for Surface {
        fn drop(&mut self) {
            unsafe {
                if !self.2.is_null() {
                    wglMakeCurrent(null_mut(), null_mut());
                    wglDeleteContext(self.2);
                }
                if let Some(dst) = self.3.take() {
                    ReleaseDC(dst.hwnd, dst.dc);
                }
                ReleaseDC(self.0, self.1);
                DestroyWindow(self.0);
            }
        }
    }
}
#[cfg(target_os = "linux")]
mod platform {
    use glow::HasContext;
    use khronos_egl as egl;
    use std::{ffi::c_void, rc::Rc};

    type Egl = egl::DynamicInstance<egl::EGL1_5>;
    pub struct Surface(Rc<Egl>, egl::Display, egl::Surface, egl::Context);

    // EGL_EXT_device_enumeration is not wrapped by khronos-egl. The returned
    // device handles are valid only while the client library stays loaded.
    fn devices(api: &Egl) -> Vec<*mut c_void> {
        let Ok(ext) = api.query_string(None, egl::EXTENSIONS) else {
            return vec![];
        };
        let ext = ext.to_string_lossy();
        let has = |name| ext.split_ascii_whitespace().any(|e| e == name);
        if !has("EGL_EXT_platform_device")
            || !(has("EGL_EXT_device_base") || has("EGL_EXT_device_enumeration"))
        {
            return vec![];
        }
        let Some(proc) = api.get_proc_address("eglQueryDevicesEXT") else {
            return vec![];
        };
        type Query = unsafe extern "system" fn(i32, *mut *mut c_void, *mut i32) -> egl::Boolean;
        // Signature from PFNEGLQUERYDEVICESEXTPROC in EGL/eglext.h.
        let query: Query = unsafe { std::mem::transmute(proc) };
        let mut count = 0;
        if unsafe { query(0, std::ptr::null_mut(), &mut count) } != egl::TRUE || count <= 0 {
            return vec![];
        }
        let mut ids = vec![std::ptr::null_mut(); count as usize];
        if unsafe { query(count, ids.as_mut_ptr(), &mut count) } != egl::TRUE {
            return vec![];
        }
        ids.truncate(count.max(0) as usize);
        ids.retain(|id| !id.is_null());
        ids
    }

    impl Surface {
        pub fn open() -> Result<(Self, glow::Context), String> {
            let api = Rc::new(unsafe { Egl::load_required() }.map_err(|e| e.to_string())?);
            let default = unsafe { api.get_display(egl::DEFAULT_DISPLAY) };
            let first = default
                .ok_or_else(|| "No EGL display".to_owned())
                .and_then(|d| Self::create(&api, d));
            // Respect the desktop's GPU choice and explicit software overrides.
            if first.as_ref().is_ok_and(|(_, gl)| !software(gl)) {
                return first;
            }
            let report = std::env::args_os().nth(1).as_deref()
                == Some(std::ffi::OsStr::new("--engine-status"));
            if report {
                match &first {
                    Ok((_, gl)) => eprintln!("EGL default display · {}", renderer(gl)),
                    Err(e) => eprintln!("EGL default display · {e}"),
                }
            }
            if std::env::var("LIBGL_ALWAYS_SOFTWARE").is_ok_and(|v| {
                matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on")
            }) {
                if report {
                    eprintln!("LIBGL_ALWAYS_SOFTWARE explicitly requests CPU rendering.");
                }
                return first;
            }

            // A window-system EGL display can silently select llvmpipe even
            // with a usable NVIDIA device. Our pbuffer needs no Wayland window.
            const PLATFORM_DEVICE_EXT: egl::Enum = 0x313F;
            let mut fallback = first;
            let ids = devices(&api);
            if report && ids.is_empty() {
                eprintln!("EGL reported no directly accessible devices.");
            }
            for (index, device) in ids.into_iter().enumerate() {
                // Only handles returned by this EGL instance are passed here.
                let candidate = unsafe {
                    api.get_platform_display(PLATFORM_DEVICE_EXT, device, &[egl::ATTRIB_NONE])
                }
                .map_err(|e| format!("EGL display error {e:?}"))
                .and_then(|display| {
                    if Some(display) == default {
                        return Err("Same as default display".into());
                    }
                    Self::create(&api, display)
                });
                if report {
                    match &candidate {
                        Ok((_, gl)) => eprintln!("EGL device {index} · {}", renderer(gl)),
                        Err(e) => eprintln!("EGL device {index} · {e}"),
                    }
                }
                let Ok(candidate) = candidate else { continue };
                if !software(&candidate.1) {
                    return Ok(candidate);
                }
                if fallback.is_err() {
                    fallback = Ok(candidate);
                }
            }
            // An unsuccessful probe may have displaced the original context.
            let (surface, gl) = fallback?;
            if api.get_current_context() != Some(surface.3) {
                api.make_current(surface.1, Some(surface.2), Some(surface.2), Some(surface.3))
                    .map_err(|e| format!("Restoring EGL context: {e:?}"))?;
            }
            Ok((surface, gl))
        }

        fn create(api: &Rc<Egl>, d: egl::Display) -> Result<(Self, glow::Context), String> {
            unsafe {
                let err = |e: egl::Error| format!("EGL {e:?}");
                api.initialize(d).map_err(err)?;
                api.bind_api(egl::OPENGL_API).map_err(err)?;
                let cfg = api
                    .choose_first_config(
                        d,
                        &[
                            egl::SURFACE_TYPE,
                            egl::PBUFFER_BIT,
                            egl::RENDERABLE_TYPE,
                            egl::OPENGL_BIT,
                            egl::NONE,
                        ],
                    )
                    .map_err(err)?
                    .ok_or("No OpenGL EGL config")?;
                let s = api
                    .create_pbuffer_surface(d, cfg, &[egl::WIDTH, 1, egl::HEIGHT, 1, egl::NONE])
                    .map_err(err)?;
                let c = api
                    .create_context(
                        d,
                        cfg,
                        None,
                        &[
                            egl::CONTEXT_MAJOR_VERSION,
                            3,
                            egl::CONTEXT_MINOR_VERSION,
                            3,
                            egl::NONE,
                        ],
                    )
                    .map_err(|e| {
                        let _ = api.destroy_surface(d, s);
                        err(e)
                    })?;
                let surface = Self(api.clone(), d, s, c);
                api.make_current(d, Some(s), Some(s), Some(c))
                    .map_err(err)?;
                let gl = glow::Context::from_loader_function(|n| {
                    api.get_proc_address(n)
                        .map_or(std::ptr::null(), |f| f as *const _)
                });
                Ok((surface, gl))
            }
        }
    }

    fn renderer(gl: &glow::Context) -> String {
        unsafe { gl.get_parameter_string(glow::RENDERER) }
    }

    fn software(gl: &glow::Context) -> bool {
        super::super::software_renderer(&renderer(gl))
    }

    #[test]
    #[ignore = "requires EGL with OpenGL 3.3"]
    fn dropping_previous_context_keeps_replacement_current() -> Result<(), String> {
        let (old, _) = Surface::open()?;
        let (new, gl) = Surface::create(&old.0, old.1)?;
        drop(old);
        assert_eq!(new.0.get_current_context(), Some(new.3));
        assert!(!renderer(&gl).is_empty());
        Ok(())
    }

    impl Drop for Surface {
        fn drop(&mut self) {
            // Dropping a rejected candidate must not unbind the selected GPU.
            if self.0.get_current_context() == Some(self.3) {
                let _ = self.0.make_current(self.1, None, None, None);
            }
            let _ = self.0.destroy_surface(self.1, self.2);
            let _ = self.0.destroy_context(self.1, self.3);
            // The same EGL display can be in use by another monitor.
        }
    }
}
pub use platform::Surface;
