//! Optional native Windows AVC path. A reader and its COM apartment stay on one playback thread.
use windows::{
    Win32::{
        Graphics::{Direct3D::D3D_DRIVER_TYPE_HARDWARE, Direct3D11::*},
        Media::MediaFoundation::*,
        System::Com::*,
    },
    core::{GUID, HSTRING, Interface, Result},
};
const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as _;
struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}
struct Platform;
impl Drop for Platform {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
        }
    }
}
pub struct Reader {
    reader: IMFSourceReader,
    pub(super) video: Option<Video>,
    _manager: IMFDXGIDeviceManager,
    _platform: Platform,
    _com: Apartment,
    last: i64,
    until: i64,
    duration: i64,
    flip: bool,
    size: (u32, u32),
}
impl Reader {
    pub fn open(path: &std::path::Path) -> Result<Self> {
        Self::open_on(path, None)
    }
    pub fn open_on(path: &std::path::Path, hwnd: Option<*mut std::ffi::c_void>) -> Result<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            let com = Apartment;
            MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
            let platform = Platform;
            let mut dev = None;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                Default::default(),
                D3D11_CREATE_DEVICE_VIDEO_SUPPORT
                    | D3D11_CREATE_DEVICE_BGRA_SUPPORT
                    | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS,
                None,
                D3D11_SDK_VERSION,
                Some(&mut dev),
                None,
                None,
            )?;
            let dev = dev.unwrap();
            let _ = dev
                .cast::<ID3D11Multithread>()?
                .SetMultithreadProtected(true);
            let mut token = 0;
            let mut manager = None;
            MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
            let manager = manager.unwrap();
            manager.ResetDevice(&dev, token)?;
            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 5)?;
            let attrs = attrs.unwrap();
            attrs.SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, &manager)?;
            attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;

            if hwnd.is_none() {
                attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
            } else {
                attrs.SetUINT32(
                    &MF_SOURCE_READER_D3D11_BIND_FLAGS,
                    D3D11_BIND_DECODER.0 as _,
                )?;
            }
            attrs.SetUINT32(&MF_LOW_LATENCY, 1)?;
            let stream = MFCreateFile(
                MF_ACCESSMODE_READ,
                MF_OPENMODE_FAIL_IF_NOT_EXIST,
                MF_FILEFLAGS_NONE,
                &HSTRING::from(path.to_string_lossy().as_ref()),
            )?;
            let reader = MFCreateSourceReaderFromByteStream(&stream, &attrs)?;
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            reader.SetStreamSelection(VIDEO, true)?;
            let media = MFCreateMediaType()?;
            media.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            media.SetGUID(
                &MF_MT_SUBTYPE,
                if hwnd.is_some() {
                    &MFVideoFormat_NV12
                } else {
                    &MFVideoFormat_RGB32
                },
            )?;
            let mut duration = reader
                .GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as _, &MF_PD_DURATION)?;
            let length = StructuredStorage::PropVariantToUInt64(&duration);
            StructuredStorage::PropVariantClear(&mut duration)?;
            let duration = length? as i64;
            let source = reader.GetNativeMediaType(VIDEO, 0)?;
            let native = source.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let (nw, nh) = ((native >> 32) as i32, native as i32);
            let (cw, ch) = crate::preferences::CURRENT.with_borrow(|p| p.canvas);
            if duration <= 0 || nw <= 0 || nh <= 0 {
                return Err(windows::core::Error::from_hresult(
                    windows::Win32::Foundation::E_INVALIDARG,
                ));
            }
            let scale = (cw as f64 / nw as f64).max(ch as f64 / nh as f64).min(1.);
            let (w, h) = (
                ((nw as f64 * scale / 2.).ceil() as i32) * 2,
                ((nh as f64 * scale / 2.).ceil() as i32) * 2,
            );
            let (w, h) = if hwnd.is_some() { (nw, nh) } else { (w, h) };
            let frame_size = ((w as u64) << 32) | h as u64;
            media.SetUINT64(&MF_MT_FRAME_SIZE, frame_size)?;
            reader.SetCurrentMediaType(VIDEO, None, &media)?;
            let actual = reader.GetCurrentMediaType(VIDEO)?;
            let range = actual
                .GetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE)
                .or_else(|_| source.GetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE))
                .unwrap_or_default();
            let matrix = actual
                .GetUINT32(&MF_MT_YUV_MATRIX)
                .or_else(|_| source.GetUINT32(&MF_MT_YUV_MATRIX))
                .unwrap_or_default();
            #[cfg(test)]
            println!("Video {w}x{h} range {range} matrix {matrix}");
            if actual.GetUINT64(&MF_MT_FRAME_SIZE)? != frame_size {
                return Err(windows::core::Error::from_hresult(
                    windows::Win32::Foundation::E_FAIL,
                ));
            }
            let flip = (actual
                .GetUINT32(&MF_MT_DEFAULT_STRIDE)
                .unwrap_or(w as u32 * 4) as i32)
                < 0;
            let video = if let Some(hwnd) = hwnd {
                Some(Video::new(
                    hwnd,
                    dev,
                    (w as _, h as _),
                    (cw as _, ch as _),
                    range,
                    matrix,
                )?)
            } else {
                None
            };
            Ok(Self {
                video,
                reader,
                _manager: manager,
                _platform: platform,
                _com: com,
                last: -1,
                until: 0,
                duration,
                flip,
                size: (w as u32, h as u32),
            })
        }
    }
    pub fn frame(&mut self, time: f32, out: &mut image::RgbaImage) -> Result<bool> {
        self.present(time, out, true)
    }
    pub fn present(
        &mut self,
        time: f32,
        out: &mut image::RgbaImage,
        capture: bool,
    ) -> Result<bool> {
        unsafe {
            let target = ((time as f64 * 10_000_000.) as i64).rem_euclid(self.duration);
            if target >= self.last && target < self.until {
                return Ok(false);
            }
            if target < self.last || target - self.last > 10_000_000 {
                self.reader
                    .SetCurrentPosition(&GUID::zeroed(), &target.into())?;
                self.last = -1;
            }
            for _ in 0..600 {
                let (mut flags, mut stamp, mut sample) = (0, 0, None);
                self.reader.ReadSample(
                    VIDEO,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut stamp),
                    Some(&mut sample),
                )?;
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    return Ok(false);
                }
                let Some(sample) = sample else { continue };
                self.last = stamp;
                let duration = sample.GetSampleDuration().unwrap_or(333333);
                self.until = stamp + duration.max(1);
                if self.until <= target {
                    continue;
                }
                if let Some(video) = &self.video {
                    video.submit(&sample, out, capture)?;
                    return Ok(true);
                }
                let buffer = sample.ConvertToContiguousBuffer()?;
                if out.dimensions() != self.size {
                    *out = image::RgbaImage::new(self.size.0, self.size.1);
                }
                if let Ok(two) = buffer.cast::<IMF2DBuffer>() {
                    two.ContiguousCopyTo(out.as_mut())?;
                } else {
                    let mut ptr = std::ptr::null_mut();
                    let mut len = 0;
                    buffer.Lock(&mut ptr, None, Some(&mut len))?;
                    if len as usize != out.len() || ptr.is_null() {
                        buffer.Unlock()?;
                        return Err(windows::core::Error::from_hresult(
                            windows::Win32::Foundation::E_FAIL,
                        ));
                    }
                    std::ptr::copy_nonoverlapping(ptr, out.as_mut_ptr(), out.len());
                    buffer.Unlock()?;
                }
                if self.flip {
                    image::imageops::flip_vertical_in_place(out);
                }
                for px in out.as_mut().chunks_exact_mut(4) {
                    px[3] = 255;
                }
                return Ok(true);
            }
            Err(windows::core::Error::from_hresult(
                windows::Win32::Foundation::E_FAIL,
            ))
        }
    }
}
#[test]
#[ignore = "Media Foundation with local video"]
fn hardware_video() {
    let dir = &crate::folders::fixtures().join("Collection/3148465307");
    let p = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .find(|e| crate::video(&e.path()))
        .unwrap();
    let mut reader = Reader::open(&p.path()).unwrap();
    let mut out = image::RgbaImage::new(0, 0);
    for i in 0..45 {
        assert!(reader.frame((i % 30) as f32 / 15., &mut out).unwrap());
    }
    assert_eq!(out.dimensions(), (1920, 1080));
    let mut small = image::imageops::thumbnail(&out, 480, 270);
    for px in small.pixels_mut() {
        px.0.swap(0, 2)
    }
    small.save("target/mf.png").unwrap();
}

// The decoder and DirectComposition share one multithread-protected device.
// Keep NV12 decoder surfaces resident, including padded rows and array slices.
pub(super) struct Video {
    dev: ID3D11VideoDevice,
    ctx: ID3D11VideoContext,
    processor: ID3D11VideoProcessor,
    enumeration: ID3D11VideoProcessorEnumerator,
    output: ID3D11VideoProcessorOutputView,
    desktop: super::sprites::Device,
}
impl Video {
    fn new(
        hwnd: *mut std::ffi::c_void,
        dev: ID3D11Device,
        (w, h): (u32, u32),
        (cw, ch): (u32, u32),
        range: u32,
        matrix: u32,
    ) -> Result<Self> {
        use windows::Win32::{
            Foundation::{HWND, RECT},
            Graphics::Dxgi::Common::DXGI_RATIONAL,
        };
        unsafe {
            let immediate = dev.GetImmediateContext()?;
            let ctx: ID3D11VideoContext = immediate.cast()?;
            let video: ID3D11VideoDevice = dev.cast()?;
            let desktop = super::sprites::Device::from_device(HWND(hwnd), cw, ch, dev, immediate)?;
            let rate = DXGI_RATIONAL {
                Numerator: 60,
                Denominator: 1,
            };
            let enumeration =
                video.CreateVideoProcessorEnumerator(&D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
                    InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
                    InputFrameRate: rate,
                    InputWidth: w,
                    InputHeight: h,
                    OutputFrameRate: rate,
                    OutputWidth: cw,
                    OutputHeight: ch,
                    Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
                })?;
            let processor = video.CreateVideoProcessor(&enumeration, 0)?;
            let back: ID3D11Texture2D = desktop.chain.GetBuffer(0)?;
            let mut output = None;
            video.CreateVideoProcessorOutputView(
                &back,
                &enumeration,
                &D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                    ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                    ..Default::default()
                },
                Some(&mut output),
            )?;
            ctx.VideoProcessorSetStreamFrameFormat(
                &processor,
                0,
                D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            );
            ctx.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);
            let scale = (cw as f64 / w as f64).max(ch as f64 / h as f64);
            let x = ((w as f64 - cw as f64 / scale) / 2.).round() as i32;
            let y = ((h as f64 - ch as f64 / scale) / 2.).round() as i32;
            ctx.VideoProcessorSetStreamSourceRect(
                &processor,
                0,
                true,
                Some(&RECT {
                    left: x,
                    top: y,
                    right: w as i32 - x,
                    bottom: h as i32 - y,
                }),
            );
            ctx.VideoProcessorSetStreamDestRect(
                &processor,
                0,
                true,
                Some(&RECT {
                    left: 0,
                    top: 0,
                    right: cw as _,
                    bottom: ch as _,
                }),
            );
            // Source metadata takes precedence over the HD video default.
            let hd = if matrix == 0 {
                h >= 720
            } else {
                matrix == MFVideoTransferMatrix_BT709.0 as u32
            };
            let full = range == MFNominalRange_0_255.0 as u32;
            ctx.VideoProcessorSetStreamColorSpace(
                &processor,
                0,
                &D3D11_VIDEO_PROCESSOR_COLOR_SPACE {
                    _bitfield: ((hd as u32) << 2) | (if full { 2 } else { 1 } << 4),
                },
            );
            Ok(Self {
                dev: video,
                ctx,
                processor,
                enumeration,
                output: output.unwrap(),
                desktop,
            })
        }
    }
    fn submit(&self, sample: &IMFSample, out: &mut image::RgbaImage, capture: bool) -> Result<()> {
        unsafe {
            let buf: IMFDXGIBuffer = sample.GetBufferByIndex(0)?.cast()?;
            let mut raw = std::ptr::null_mut();
            buf.GetResource(&ID3D11Texture2D::IID, &mut raw)?;
            let resource = ID3D11Texture2D::from_raw(raw);
            let mut view = None;
            self.dev.CreateVideoProcessorInputView(
                &resource,
                &self.enumeration,
                &D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                    FourCC: 0,
                    ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                    Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                        Texture2D: D3D11_TEX2D_VPIV {
                            MipSlice: 0,
                            ArraySlice: buf.GetSubresourceIndex()?,
                        },
                    },
                },
                Some(&mut view),
            )?;
            let mut stream = D3D11_VIDEO_PROCESSOR_STREAM {
                Enable: true.into(),
                pInputSurface: std::mem::ManuallyDrop::new(view),
                ..Default::default()
            };
            let result = self.ctx.VideoProcessorBlt(
                &self.processor,
                &self.output,
                0,
                std::slice::from_ref(&stream),
            );
            std::mem::ManuallyDrop::drop(&mut stream.pInputSurface);
            result?;
            if capture {
                self.desktop.read(out)?;
                for px in out.as_mut().chunks_exact_mut(4) {
                    px[3] = 255;
                }
            } else if !out.is_empty() {
                *out = Default::default();
            }
            self.desktop.present()
        }
    }
}
