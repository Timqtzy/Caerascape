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
                D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT,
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

            attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
            attrs.SetUINT32(&MF_LOW_LATENCY, 1)?;
            let reader = MFCreateSourceReaderFromURL(
                &HSTRING::from(path.to_string_lossy().as_ref()),
                &attrs,
            )?;
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            reader.SetStreamSelection(VIDEO, true)?;
            let media = MFCreateMediaType()?;
            media.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            media.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            let mut duration = reader
                .GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as _, &MF_PD_DURATION)?;
            let length = StructuredStorage::PropVariantToUInt64(&duration);
            StructuredStorage::PropVariantClear(&mut duration)?;
            let duration = length? as i64;
            let native = reader
                .GetNativeMediaType(VIDEO, 0)?
                .GetUINT64(&MF_MT_FRAME_SIZE)?;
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
            let frame_size = ((w as u64) << 32) | h as u64;
            media.SetUINT64(&MF_MT_FRAME_SIZE, frame_size)?;
            reader.SetCurrentMediaType(VIDEO, None, &media)?;
            let actual = reader.GetCurrentMediaType(VIDEO)?;
            if actual.GetUINT64(&MF_MT_FRAME_SIZE)? != frame_size {
                return Err(windows::core::Error::from_hresult(
                    windows::Win32::Foundation::E_FAIL,
                ));
            }
            let flip = (actual
                .GetUINT32(&MF_MT_DEFAULT_STRIDE)
                .unwrap_or(w as u32 * 4) as i32)
                < 0;
            Ok(Self {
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
    let dir = std::path::Path::new("Caerascape-Native/Collection/3148465307");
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
