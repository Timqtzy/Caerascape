//! Optional render-endpoint analysis. No microphone, recording file or playback of captured samples.
use windows::Win32::{Media::Audio::*, System::Com::*};
use windows::core::Result;
struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}
pub struct Loopback {
    capture: IAudioCaptureClient,
    client: IAudioClient,
    _com: Apartment,
    samples: [[f32; 2]; 256],
    endpoint: Option<String>,
    last: std::time::Instant,
    reload: bool,
}
impl Loopback {
    pub fn open(reload: bool) -> Result<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            let com = Apartment;
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device = devices.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let format = WAVEFORMATEX {
                wFormatTag: 3,
                nChannels: 2,
                nSamplesPerSec: 48000,
                nAvgBytesPerSec: 384000,
                nBlockAlign: 8,
                wBitsPerSample: 32,
                cbSize: 0,
            };
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK
                    | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                    | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                2000000,
                0,
                &format,
                None,
            )?;
            let capture: IAudioCaptureClient = client.GetService()?;
            client.Start()?;
            Ok(Self {
                capture,
                client,
                _com: com,
                samples: [[0.; 2]; 256],
                endpoint: crate::policy::default_output(),
                last: std::time::Instant::now(),
                reload,
            })
        }
    }
    pub fn update(
        &mut self,
        spectrum: &mut super::audio::Spectrum,
        p: &crate::preferences::Options,
    ) -> Result<()> {
        if self.reload && self.last.elapsed().as_secs() >= 2 {
            self.last = std::time::Instant::now();
            if self.endpoint != crate::policy::default_output() {
                *self = Self::open(true)?;
            }
        }
        let mut received = false;
        unsafe {
            for _ in 0..64 {
                if self.capture.GetNextPacketSize()? == 0 {
                    break;
                }
                let mut data = std::ptr::null_mut();
                let (mut count, mut flags) = (0, 0);
                self.capture
                    .GetBuffer(&mut data, &mut count, &mut flags, None, None)?;
                if count == 0 {
                    break;
                }
                let n = (count as usize).min(256);
                self.samples.copy_within(n.., 0);
                let tail = &mut self.samples[256 - n..];
                if data.is_null() || flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                    tail.fill([0.; 2]);
                } else {
                    // GetBuffer's requested format is interleaved stereo IEEE float.
                    let start = data.cast::<[f32; 2]>().add(count as usize - n);
                    for (i, sample) in tail.iter_mut().enumerate() {
                        *sample = start.add(i).read_unaligned();
                    }
                }
                self.capture.ReleaseBuffer(count)?;
                received = true;
            }
        }
        if !received {
            self.samples.fill([0.; 2]);
        }
        super::audio::analyze(&self.samples, spectrum, p);
        Ok(())
    }
}
impl Drop for Loopback {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}
