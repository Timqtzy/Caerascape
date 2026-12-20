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
    pub struct Surface(HWND, HDC, HGLRC);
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
                let mut surface = Self(window, dc, null_mut());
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
    impl Drop for Surface {
        fn drop(&mut self) {
            unsafe {
                if !self.2.is_null() {
                    wglMakeCurrent(null_mut(), null_mut());
                    wglDeleteContext(self.2);
                }
                ReleaseDC(self.0, self.1);
                DestroyWindow(self.0);
            }
        }
    }
}
#[cfg(target_os = "linux")]
mod platform {
    use khronos_egl as egl;
    pub struct Surface(
        egl::DynamicInstance<egl::EGL1_5>,
        egl::Display,
        egl::Surface,
        egl::Context,
    );
    impl Surface {
        pub fn open() -> Result<(Self, glow::Context), String> {
            unsafe {
                let api = egl::DynamicInstance::<egl::EGL1_5>::load_required()
                    .map_err(|e| e.to_string())?;
                let d = api
                    .get_display(egl::DEFAULT_DISPLAY)
                    .ok_or("No EGL display")?;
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
                    .map_err(err)?;
                api.make_current(d, Some(s), Some(s), Some(c))
                    .map_err(err)?;
                let gl = glow::Context::from_loader_function(|n| {
                    api.get_proc_address(n)
                        .map_or(std::ptr::null(), |f| f as *const _)
                });
                Ok((Self(api, d, s, c), gl))
            }
        }
    }
    impl Drop for Surface {
        fn drop(&mut self) {
            let _ = self.0.make_current(self.1, None, None, None);
            let _ = self.0.destroy_surface(self.1, self.2);
            let _ = self.0.destroy_context(self.1, self.3);
            // The same EGL display can be in use by another monitor.
        }
    }
}
pub use platform::Surface;
