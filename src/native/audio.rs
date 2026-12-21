use super::*;
use std::sync::{Arc, Mutex, mpsc};
use symphonia::core::{
    audio::SampleBuffer, codecs::Decoder, formats::FormatReader, io::MediaSourceStream, probe::Hint,
};
struct Stream {
    path: PathBuf,
    reader: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    id: u32,
    step: f64,
    pos: f64,
    buf: Vec<[f32; 2]>,
    repeat: bool,
}
impl Stream {
    fn new(path: PathBuf, repeat: bool, speed: f32) -> R<Self> {
        let file = std::fs::File::open(&path).map_err(err)?;
        let src = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        hint.with_extension(path.extension().and_then(|e| e.to_str()).unwrap_or(""));
        let reader = symphonia::default::get_probe()
            .format(&hint, src, &Default::default(), &Default::default())
            .map_err(err)?
            .format;
        let track = reader
            .tracks()
            .iter()
            .find(|t| t.codec_params.sample_rate.is_some())
            .ok_or("Missing audio track")?;
        let id = track.id;
        let step = track.codec_params.sample_rate.unwrap() as f64 / 44100. * speed as f64;
        let decoder = symphonia::default::get_codecs()
            .make(&track.codec_params, &Default::default())
            .map_err(err)?;
        Ok(Self {
            path,
            reader,
            decoder,
            id,
            step,
            pos: 0.,
            buf: vec![],
            repeat,
        })
    }
    fn refill(&mut self) -> R<()> {
        for _ in 0..256 {
            let packet = self.reader.next_packet().map_err(err)?;
            if packet.track_id() != self.id {
                continue;
            }
            let Ok(data) = self.decoder.decode(&packet) else {
                continue;
            };
            let channels = data.spec().channels.count();
            if channels == 0 || data.frames() == 0 {
                continue;
            }
            let mut samples = SampleBuffer::<f32>::new(data.capacity() as u64, *data.spec());
            samples.copy_interleaved_ref(data);
            self.pos -= self.buf.len() as f64;
            self.buf.clear();
            self.buf.extend(
                samples
                    .samples()
                    .chunks_exact(channels)
                    .map(|a| [a[0], a[1.min(channels - 1)]]),
            );
            return Ok(());
        }
        Err("Audio packet limit".into())
    }
    fn mix(&mut self, out: &mut [[f32; 2]], gain: f32, speed: f32) -> bool {
        for frame in out {
            while self.pos >= self.buf.len() as f64 {
                if self.refill().is_err() {
                    if !self.repeat {
                        return false;
                    }
                    let Ok(mut s) = Self::new(self.path.clone(), true, speed) else {
                        return false;
                    };
                    if s.refill().is_err() {
                        return false;
                    }
                    *self = s;
                }
            }
            let a = self.buf[self.pos as usize];
            let b = self.buf.get(self.pos as usize + 1).copied().unwrap_or(a);
            for k in 0..2 {
                frame[k] += (a[k] + (b[k] - a[k]) * self.pos.fract() as f32) * gain
            }
            self.pos += self.step;
        }
        true
    }
}
// One complex transform carries the two real channels. Keeping them
// separate prevents out-of-phase stereo from cancelling visual effects.
pub type Spectrum = [[f32; 128]; 2];
pub struct Audio {
    #[cfg_attr(not(windows), allow(dead_code))]
    pub paused: Arc<std::sync::atomic::AtomicBool>,
    send: mpsc::Sender<(PathBuf, Option<f32>)>,
    pub spectrum: Arc<Mutex<Spectrum>>,
}
impl Audio {
    pub fn start(
        music: Option<(PathBuf, f32)>,
        mute: bool,
        speed: f32,
        reactive: bool,
        cues: bool,
    ) -> Self {
        let paused = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let freeze = paused.clone();
        let opts = crate::preferences::CURRENT.with_borrow(Clone::clone);
        let (send, recv) = mpsc::channel::<(PathBuf, Option<f32>)>();
        let spectrum = Arc::new(Mutex::new([[0.; 128]; 2]));
        if (music.is_none() && (!cues || mute)) || (mute && !reactive) {
            return Self {
                send,
                spectrum,
                paused,
            };
        }
        let spec = spectrum.clone();
        std::thread::spawn(move || {
            let mut music =
                music.and_then(|(p, v)| Stream::new(p, true, speed).ok().map(|s| (s, v)));
            let mut voice = None;
            let mut sink = if mute || music.is_none() {
                None
            } else {
                output::Sink::open()
            };
            #[cfg(windows)]
            let mut endpoint = if !mute && opts.reload {
                crate::policy::default_output()
            } else {
                None
            };
            #[cfg(windows)]
            let mut checked = std::time::Instant::now();
            let mut smooth = [[0.; 128]; 2];
            let mut deadline = std::time::Instant::now();
            loop {
                if music.is_none() && voice.is_none() {
                    sink = None;
                    let Ok((p, gain)) = recv.recv() else { break };
                    voice = Stream::new(p, false, speed).ok().map(|v| (v, gain));
                    if voice.is_none() {
                        continue;
                    }
                    if !mute {
                        sink = output::Sink::open();
                    }
                    deadline = std::time::Instant::now();
                }
                match recv.try_recv() {
                    Ok((p, gain)) => voice = Stream::new(p, false, speed).ok().map(|v| (v, gain)),
                    Err(mpsc::TryRecvError::Disconnected) => break,
                    _ => {}
                }
                if freeze.load(std::sync::atomic::Ordering::Relaxed) {
                    std::thread::sleep(std::time::Duration::from_millis(40));
                    deadline = std::time::Instant::now();
                    continue;
                }
                #[cfg(windows)]
                if !mute && opts.reload && checked.elapsed().as_secs() >= 2 {
                    let next = crate::policy::default_output();
                    if next != endpoint || sink.is_none() {
                        sink = output::Sink::open();
                        endpoint = next;
                        deadline = std::time::Instant::now();
                    }
                    checked = std::time::Instant::now();
                }
                let mut frames = [[0.; 2]; 1024];
                if let Some((stream, gain)) = &mut music {
                    stream.mix(&mut frames, *gain, speed);
                }
                if let Some((v, gain)) = &mut voice
                    && !v.mix(
                        &mut frames,
                        gain.unwrap_or_else(|| num(&opts.props["voicevolume"], 20.) / 100.),
                        speed,
                    )
                {
                    voice = None
                }
                if reactive {
                    analyze(&frames, &mut smooth, &opts);
                    *spec.lock().unwrap() = smooth;
                }
                if let Some(device) = &mut sink {
                    let pcm = frames.map(|v| {
                        v.map(|x| ((x * opts.volume as f32 / 100.).clamp(-1., 1.) * 32767.) as i16)
                    });
                    if !device.write(bytemuck::cast_slice(&pcm)) {
                        deadline = std::time::Instant::now();
                        sink = None
                    }
                } else {
                    deadline += std::time::Duration::from_secs_f64(1024. / 44100.);
                    std::thread::sleep(
                        deadline.saturating_duration_since(std::time::Instant::now()),
                    );
                }
            }
        });
        Self {
            send,
            spectrum,
            paused,
        }
    }
    pub fn cue(&self, path: PathBuf) {
        let _ = self.send.send((path, None));
    }
    pub fn play(&self, path: PathBuf, gain: f32) {
        let _ = self.send.send((path, Some(gain)));
    }
}
#[cfg(windows)]
mod output {
    use windows_sys::Win32::Media::Audio::*;
    const SIZE: u32 = std::mem::size_of::<WAVEHDR>() as u32;
    // WinMM owns each submitted buffer until WHDR_DONE or waveOutReset.
    struct Block {
        head: WAVEHDR,
        data: [u8; 4096],
    }
    pub struct Sink {
        handle: HWAVEOUT,
        blocks: Box<[Block; 3]>,
        index: usize,
    }
    impl Sink {
        pub fn open() -> Option<Self> {
            unsafe {
                let mut handle = std::ptr::null_mut();
                let format = WAVEFORMATEX {
                    wFormatTag: 1,
                    nChannels: 2,
                    nSamplesPerSec: 44100,
                    nAvgBytesPerSec: 176400,
                    nBlockAlign: 4,
                    wBitsPerSample: 16,
                    cbSize: 0,
                };
                if waveOutOpen(&mut handle, u32::MAX, &format, 0, 0, 0) != 0 {
                    return None;
                }
                let mut sink = Self {
                    handle,
                    blocks: Box::new(std::array::from_fn(|_| Block {
                        head: WAVEHDR::default(),
                        data: [0; 4096],
                    })),
                    index: 0,
                };
                for b in sink.blocks.iter_mut() {
                    b.head.lpData = b.data.as_mut_ptr();
                    b.head.dwBufferLength = 4096;
                    if waveOutPrepareHeader(handle, &mut b.head, SIZE) != 0 {
                        return None;
                    }
                }
                Some(sink)
            }
        }
        pub fn write(&mut self, data: &[u8]) -> bool {
            unsafe {
                let b = &mut self.blocks[self.index % 3];
                if self.index >= 3 {
                    for _ in 0..500 {
                        if std::ptr::read_volatile(&raw const b.head.dwFlags) & 1 != 0 {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(1))
                    }
                    if b.head.dwFlags & 1 == 0 {
                        return false;
                    }
                }
                b.data.copy_from_slice(data);
                self.index += 1;
                waveOutWrite(self.handle, &mut b.head, SIZE) == 0
            }
        }
    }
    impl Drop for Sink {
        fn drop(&mut self) {
            unsafe {
                waveOutReset(self.handle);
                for b in self.blocks.iter_mut() {
                    waveOutUnprepareHeader(self.handle, &mut b.head, SIZE);
                }
                waveOutClose(self.handle);
            }
        }
    }
}
#[cfg(target_os = "linux")]
mod output {
    use libloading::Library;
    use std::{
        ffi::c_void,
        ptr::{null, null_mut},
    };
    type Ptr = *mut c_void;
    type Write = unsafe extern "C" fn(Ptr, *const u8, usize, *mut i32) -> i32;
    type Free = unsafe extern "C" fn(Ptr);
    #[repr(C)]
    struct Spec {
        format: i32,
        rate: u32,
        channels: u8,
    }
    pub struct Sink {
        handle: Ptr,
        write: Write,
        free: Free,
        _lib: Library,
    }
    impl Sink {
        pub fn open() -> Option<Self> {
            unsafe {
                let lib = Library::new("libpulse-simple.so.0").ok()?;
                let new = lib
                    .get::<unsafe extern "C" fn(
                        *const i8,
                        *const i8,
                        i32,
                        *const i8,
                        *const i8,
                        *const Spec,
                        *const c_void,
                        *const c_void,
                        *mut i32,
                    ) -> Ptr>(b"pa_simple_new")
                    .ok()?;
                let write = *lib.get::<Write>(b"pa_simple_write").ok()?;
                let free = *lib.get::<Free>(b"pa_simple_free").ok()?;
                let handle = new(
                    null(),
                    c"Caerascape".as_ptr(),
                    1,
                    null(),
                    c"Wallpaper".as_ptr(),
                    &Spec {
                        format: 3,
                        rate: 44100,
                        channels: 2,
                    },
                    null(),
                    null(),
                    null_mut(),
                );
                if handle.is_null() {
                    return None;
                }
                Some(Self {
                    handle,
                    write,
                    free,
                    _lib: lib,
                })
            }
        }
        pub fn write(&mut self, b: &[u8]) -> bool {
            unsafe { (self.write)(self.handle, b.as_ptr(), b.len(), null_mut()) == 0 }
        }
    }
    impl Drop for Sink {
        fn drop(&mut self) {
            unsafe { (self.free)(self.handle) }
        }
    }
}
#[test]
#[ignore = "private soundtracks"]
fn decode_tracks() {
    for item in std::fs::read_dir(crate::folders::fixtures().join("Collection"))
        .unwrap()
        .flatten()
    {
        for file in std::fs::read_dir(item.path().join("assets/audio"))
            .or_else(|_| std::fs::read_dir(item.path()))
            .unwrap()
            .flatten()
        {
            let p = file.path();
            if matches!(
                p.extension().and_then(|s| s.to_str()),
                Some("mp3" | "ogg" | "mp4")
            ) {
                let mut stream = Stream::new(p.clone(), false, 1.).unwrap();
                assert!(stream.mix(&mut [[0.; 2]; 1024], 1., 1.), "{p:?}");
            }
        }
    }
}

pub fn analyze(frames: &[[f32; 2]], smooth: &mut Spectrum, opts: &crate::preferences::Options) {
    // 256-point radix-2 FFT. The original spectrum omitted the DC bin.
    static WINDOW: std::sync::LazyLock<[f32; 256]> = std::sync::LazyLock::new(|| {
        std::array::from_fn(|i| 0.25 - 0.25 * (std::f32::consts::TAU * i as f32 / 255.).cos())
    });
    let mut bins = [glam::Vec2::ZERO; 256];
    for (i, f) in frames[..256].iter().enumerate() {
        bins[(i as u8).reverse_bits() as usize] = glam::Vec2::from_array(*f) * WINDOW[i];
    }
    for stage in 1..=8 {
        let step = 1 << stage;
        let turn = glam::Vec2::from_angle(std::f32::consts::TAU / step as f32);
        for block in bins.chunks_exact_mut(step) {
            let (even, odd) = block.split_at_mut(step / 2);
            let mut phase = glam::Vec2::X;
            for (a, b) in even.iter_mut().zip(odd) {
                let tmp = phase.rotate(*b);
                *b = *a - tmp;
                *a += tmp;
                phase = phase.rotate(turn);
            }
        }
    }
    for j in 1..=128 {
        let a = bins[j];
        let b = bins[256 - j] * glam::Vec2::new(1., -1.);
        // The Hann window includes the 1/2 needed to separate the spectra.
        for (channel, signal) in smooth.iter_mut().zip([a + b, a - b]) {
            let w = &mut channel[j - 1];
            let amplitude = ((signal.length() + 1e-5).log10() * 0.26 + 0.37).clamp(0., 1.);
            let level = if amplitude * 100. < opts.threshold as f32 {
                0.
            } else {
                (amplitude * opts.level as f32 / 50.).min(1.)
            };
            *w = level.max(*w * 0.85);
        }
    }
}

#[test]
fn stereo_separation() {
    let mut band = [[0.; 128]; 2];
    let tone = |i: usize| (i as f32 * std::f32::consts::TAU * 7. / 256.).sin() * 0.15;
    let stereo: Vec<_> = (0..256).map(|i| [tone(i), -tone(i)]).collect();
    analyze(&stereo, &mut band, &Default::default());
    assert!(band[0][6] > 0.35 && (band[0][6] - band[1][6]).abs() < 0.001);
    let left: Vec<_> = (0..256).map(|i| [tone(i), 0.]).collect();
    band = [[0.; 128]; 2];
    analyze(&left, &mut band, &Default::default());
    assert!(band[0][6] > 0.35 && band[1][6] < 0.001);
}

#[cfg(test)]
pub struct TestTrack {
    stream: Stream,
    gain: f32,
    position: usize,
}
#[cfg(test)]
impl TestTrack {
    pub fn open(source: &(PathBuf, f32)) -> R<Self> {
        Ok(Self {
            stream: Stream::new(source.0.clone(), true, 1.)?,
            gain: source.1,
            position: 0,
        })
    }
    pub fn sample(&mut self, time: f32, spectrum: &mut Spectrum) {
        while self.position + 1024 <= (time * 44100.) as usize {
            let mut frames = [[0.; 2]; 1024];
            assert!(self.stream.mix(&mut frames, self.gain, 1.));
            crate::preferences::CURRENT.with_borrow(|opts| analyze(&frames, spectrum, opts));
            self.position += 1024;
        }
    }
}

#[test]
fn spectrum_tone_and_silence() {
    let samples: Vec<_> = (0..256)
        .map(|i| [(i as f32 * std::f32::consts::TAU * 5. / 256.).sin() * 0.1; 2])
        .collect();
    let mut spectrum = [[0.; 128]; 2];
    let p = Default::default();
    analyze(&samples, &mut spectrum, &p);
    assert!(spectrum[0][4] > spectrum[0][40]);
    let before = spectrum[0][4];
    analyze(&[[0.; 2]; 256], &mut spectrum, &p);
    assert!(spectrum[0][4] < before);
}
