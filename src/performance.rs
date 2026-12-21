//! Sample only while Engine status is visible. Driver calls stay off the UI and render threads.
use eframe::egui;
use std::{
    collections::HashMap,
    sync::{atomic::Ordering, mpsc},
    time::{Duration, Instant},
};

type Players = HashMap<String, crate::Active>;
const INTERVAL: Duration = Duration::from_secs(1);
const MIB: f64 = 1048576.;

#[derive(Clone, Copy, Debug)]
struct Cpu {
    total: u64,
    idle: u64,
    process: u64,
}
impl Cpu {
    fn usage(self, old: Self) -> Option<(f64, f64)> {
        let total = self.total.checked_sub(old.total)?;
        if total == 0 {
            return None;
        }
        let busy = total.checked_sub(self.idle.checked_sub(old.idle)?)?;
        let percent = |t: u64| 100. * t.min(total) as f64 / total as f64;
        Some((
            percent(self.process.checked_sub(old.process)?),
            percent(busy),
        ))
    }
}

#[derive(Default, Debug)]
struct Sample {
    cpu: Option<Cpu>,
    rss: Option<u64>,
    ram: Option<u64>,
    gpu: Option<u32>,
    vram: Option<u64>,
    temp: Option<u32>,
}

#[cfg(target_os = "linux")]
fn linux_cpu(stat: &str, process: &str) -> Option<Cpu> {
    // Guest times are already included in user and nice. The command can contain ')' and spaces.
    let ticks = stat
        .lines()
        .next()?
        .split_whitespace()
        .skip(1)
        .take(8)
        .map(str::parse::<u64>)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    let mut fields = process.rsplit_once(')')?.1.split_whitespace().skip(11);
    Some(Cpu {
        total: ticks.iter().sum(),
        idle: ticks.get(3)? + ticks.get(4)?,
        process: fields.next()?.parse::<u64>().ok()? + fields.next()?.parse::<u64>().ok()?,
    })
}

#[cfg(target_os = "linux")]
fn system() -> Sample {
    use std::fs::read_to_string;
    let read = |path| read_to_string(path).unwrap_or_default();
    let bytes = |s: &str, key: &str| -> Option<u64> {
        Some(
            s.lines()
                .find_map(|l| l.strip_prefix(key))?
                .split_whitespace()
                .next()?
                .parse::<u64>()
                .ok()?
                * 1024,
        )
    };
    let mem = read("/proc/meminfo");
    Sample {
        cpu: linux_cpu(&read("/proc/stat"), &read("/proc/self/stat")),
        rss: bytes(&read("/proc/self/status"), "VmRSS:"),
        ram: bytes(&mem, "MemTotal:")
            .zip(bytes(&mem, "MemAvailable:"))
            .and_then(|(a, b)| a.checked_sub(b)),
        ..Default::default()
    }
}

#[cfg(windows)]
fn system() -> Sample {
    use windows_sys::Win32::{
        Foundation::FILETIME,
        System::{ProcessStatus::*, SystemInformation::*, Threading::*},
    };
    let mut s = Sample::default();
    let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    // All output buffers are local and initialized. GetCurrentProcess returns a pseudo-handle.
    unsafe {
        let pid = crate::ipc::PARENT.load(Ordering::Relaxed);
        let p = if pid == 0 {
            GetCurrentProcess()
        } else {
            OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, 0, pid)
        };
        if p.is_null() {
            return s;
        }
        let [
            mut idle,
            mut kernel,
            mut user,
            mut start,
            mut end,
            mut pk,
            mut pu,
        ] = [FILETIME::default(); 7];
        if GetSystemTimes(&mut idle, &mut kernel, &mut user) != 0
            && GetProcessTimes(p, &mut start, &mut end, &mut pk, &mut pu) != 0
        {
            s.cpu = Some(Cpu {
                total: ticks(kernel) + ticks(user),
                idle: ticks(idle),
                process: ticks(pk) + ticks(pu),
            });
        }
        let mut mem = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        if GlobalMemoryStatusEx(&mut mem) != 0 {
            s.ram = Some(mem.ullTotalPhys - mem.ullAvailPhys)
        }
        let mut info = PROCESS_MEMORY_COUNTERS::default();
        if K32GetProcessMemoryInfo(p, &mut info, size_of::<PROCESS_MEMORY_COUNTERS>() as u32) != 0 {
            s.rss = Some(info.WorkingSetSize as u64);
        }
        if pid != 0 {
            windows_sys::Win32::Foundation::CloseHandle(p);
        }
    }
    s
}

mod nvidia {
    use super::Sample;
    use libloading::Library;
    type Device = *mut std::ffi::c_void;
    type Status = i32;
    #[repr(C)]
    #[derive(Default)]
    struct Util {
        gpu: u32,
        memory: u32,
    }
    #[repr(C)]
    #[derive(Default)]
    struct Memory {
        total: u64,
        free: u64,
        used: u64,
    }

    pub struct Driver {
        device: Device,
        utilization: unsafe extern "C" fn(Device, *mut Util) -> Status,
        memory: unsafe extern "C" fn(Device, *mut Memory) -> Status,
        temperature: unsafe extern "C" fn(Device, u32, *mut u32) -> Status,
        shutdown: unsafe extern "C" fn() -> Status,
        _library: Library,
    }
    impl Driver {
        pub fn open() -> Option<Self> {
            // NVML v1 memory layout. Keep the library alive until the matching shutdown.
            unsafe {
                #[cfg(windows)]
                let lib = libloading::os::windows::Library::load_with_flags("nvml.dll", 0x800)
                    .ok()
                    .map(Library::from)?;
                #[cfg(target_os = "linux")]
                let lib = Library::new("libnvidia-ml.so.1").ok()?;
                let init = lib
                    .get::<unsafe extern "C" fn() -> Status>(b"nvmlInit_v2")
                    .ok()?;
                let get = lib
                    .get::<unsafe extern "C" fn(u32, *mut Device) -> Status>(
                        b"nvmlDeviceGetHandleByIndex_v2",
                    )
                    .ok()?;
                let utilization = *lib.get(b"nvmlDeviceGetUtilizationRates").ok()?;
                let memory = *lib.get(b"nvmlDeviceGetMemoryInfo").ok()?;
                let temperature = *lib.get(b"nvmlDeviceGetTemperature").ok()?;
                let shutdown = *lib
                    .get::<unsafe extern "C" fn() -> Status>(b"nvmlShutdown")
                    .ok()?;
                if init() != 0 {
                    return None;
                }
                let mut device = std::ptr::null_mut();
                if get(0, &mut device) != 0 {
                    shutdown();
                    return None;
                }
                Some(Self {
                    device,
                    utilization,
                    memory,
                    temperature,
                    shutdown,
                    _library: lib,
                })
            }
        }
        pub fn sample(&self, s: &mut Sample) {
            let mut util = Util::default();
            let mut mem = Memory::default();
            let mut temp = 0;
            unsafe {
                if (self.utilization)(self.device, &mut util) == 0 {
                    s.gpu = Some(util.gpu)
                }
                if (self.memory)(self.device, &mut mem) == 0 {
                    s.vram = Some(mem.used)
                }
                if (self.temperature)(self.device, 0, &mut temp) == 0 {
                    s.temp = Some(temp)
                }
            }
        }
    }
    impl Drop for Driver {
        fn drop(&mut self) {
            unsafe {
                (self.shutdown)();
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn drm(s: &mut Sample) {
    use std::fs;
    for entry in fs::read_dir("/sys/class/drm")
        .into_iter()
        .flatten()
        .flatten()
    {
        if !entry
            .file_name()
            .to_string_lossy()
            .strip_prefix("card")
            .is_some_and(|n| n.parse::<u32>().is_ok())
        {
            continue;
        }
        let dir = entry.path().join("device");
        let read = |path| fs::read_to_string(path).ok()?.trim().parse::<u64>().ok();
        s.gpu = read(dir.join("gpu_busy_percent")).map(|v| v as u32);
        s.vram = read(dir.join("mem_info_vram_used"));
        if s.gpu.is_some() || s.vram.is_some() {
            s.temp = fs::read_dir(dir.join("hwmon"))
                .into_iter()
                .flatten()
                .flatten()
                .find_map(|d| read(d.path().join("temp1_input")))
                .map(|v| (v / 1000) as u32);
            break;
        }
    }
}

#[derive(Default, Clone, Copy)]
struct Reading {
    now: Option<f64>,
    sum: f64,
    count: u64,
    peak: f64,
}
impl Reading {
    fn record(&mut self, x: Option<f64>) {
        self.now = x;
        if let Some(v) = x {
            self.sum += v;
            self.count += 1;
            self.peak = self.peak.max(v);
        }
    }
    fn row(self, ui: &mut egui::Ui, name: &str, unit: &str) {
        ui.add(egui::Label::new(name).truncate())
            .on_hover_text(name);
        let valid = self.count > 0;
        for value in [
            self.now,
            valid.then(|| self.sum / self.count as f64),
            valid.then_some(self.peak),
        ] {
            ui.monospace(value.map_or_else(|| "—".to_owned(), |v| format!("{v:.1}{unit}")));
        }
        ui.end_row();
    }
}

pub struct Monitor {
    samples: mpsc::Receiver<Vec<Option<f64>>>,
    rows: Vec<(String, &'static str, Reading)>,
    players: Vec<(String, Instant)>,
    started: Instant,
}
impl Monitor {
    pub fn start(playing: &Players) -> Self {
        let mut players: Vec<_> = playing
            .iter()
            .map(|(id, p)| (id.clone(), p.since))
            .collect();
        players.sort();
        let mut counters = Vec::new();
        let mut rows = Vec::new();
        for (id, _) in &players {
            if let Some(frames) = &playing[id].desktop.frames {
                counters.push(frames.clone());
                rows.push((format!("FPS · {id}"), "", Reading::default()));
            }
        }
        for (name, unit) in [
            (
                if cfg!(windows) {
                    "Player CPU"
                } else {
                    "App CPU"
                },
                "%",
            ),
            (
                if cfg!(windows) {
                    "Player RAM"
                } else {
                    "App RAM"
                },
                " MiB",
            ),
            ("System CPU", "%"),
            ("System RAM", " GiB"),
            ("GPU load", "%"),
            ("VRAM", " MiB"),
            ("GPU temp", " °C"),
        ] {
            rows.push((name.to_owned(), unit, Reading::default()));
        }
        let (tx, samples) = mpsc::sync_channel(2);
        std::thread::spawn(move || {
            let driver = nvidia::Driver::open();
            let mut prev = None;
            let mut previous_time = None;
            let mut last = vec![0; counters.len()];
            loop {
                let mut s = system();
                if let Some(d) = &driver {
                    d.sample(&mut s)
                }
                #[cfg(target_os = "linux")]
                if driver.is_none() {
                    drm(&mut s)
                }
                let now = Instant::now();
                let elapsed = previous_time
                    .replace(now)
                    .map(|t| now.duration_since(t).as_secs_f64());
                let usage = s.cpu.zip(prev).and_then(|(new, old)| new.usage(old));
                let mut values = Vec::new();
                for (counter, old) in counters.iter().zip(&mut last) {
                    let count = counter.load(Ordering::Relaxed);
                    values.push(
                        elapsed
                            .filter(|t| *t > 0.)
                            .map(|t| count.saturating_sub(*old) as f64 / t),
                    );
                    *old = count;
                }
                values.extend([
                    usage.map(|v| v.0),
                    s.rss.map(|v| v as f64 / MIB),
                    usage.map(|v| v.1),
                    s.ram.map(|v| v as f64 / MIB / 1024.),
                    s.gpu.map(f64::from),
                    s.vram.map(|v| v as f64 / MIB),
                    s.temp.map(f64::from),
                ]);
                if tx.send(values).is_err() {
                    break;
                }
                prev = s.cpu;
                std::thread::sleep(INTERVAL);
            }
        });
        Self {
            samples,
            rows,
            players,
            started: Instant::now(),
        }
    }
    pub fn show(&mut self, ui: &mut egui::Ui, playing: &Players) {
        if self.players.len() != playing.len()
            || self
                .players
                .iter()
                .any(|(id, time)| playing.get(id).map(|p| p.since) != Some(*time))
        {
            *self = Self::start(playing);
        }
        ui.horizontal(|ui| {
            ui.strong("Live performance");
            ui.weak(format!("{} s", self.started.elapsed().as_secs()));
            if ui.button("Reset measurements").clicked() {
                *self = Self::start(playing)
            }
        });
        for values in self.samples.try_iter() {
            for ((_, _, r), value) in self.rows.iter_mut().zip(values) {
                r.record(value)
            }
        }
        ui.ctx().request_repaint_after(INTERVAL);
        egui::Grid::new("live_performance")
            .striped(true)
            .min_col_width(105.)
            .max_col_width(125.)
            .show(ui, |ui| {
                for label in ["Resource", "Current", "Average", "Peak"] {
                    ui.strong(label);
                }
                ui.end_row();
                for (name, unit, r) in &self.rows {
                    r.row(ui, name, unit)
                }
            });
        ui.small("App includes the UI and internal renderer. CPU uses all cores as 100%. GPU readings cover the entire device. A dash means pending or unavailable.");
        if playing.is_empty() {
            ui.small("Start a wallpaper to measure render FPS.");
        } else if playing.values().any(|p| p.desktop.frames.is_none()) {
            ui.small("FPS is unavailable for still images and external players.");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cpu_delta() {
        let a = Cpu {
            total: 1000,
            idle: 400,
            process: 10,
        };
        let b = Cpu {
            total: 1200,
            idle: 450,
            process: 20,
        };
        assert_eq!(b.usage(a), Some((5., 75.)));
        assert_eq!(b.usage(b), None);
        assert_eq!(a.usage(b), None);
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn proc_fields() {
        let c = linux_cpu(
            "cpu 10 1 2 60 3 1 2 1 9 1",
            "12 (a ) b) R 4 5 6 7 8 9 10 11 12 13 14 15 16",
        )
        .unwrap();
        assert_eq!((c.total, c.idle, c.process), (80, 63, 29));
    }
    #[test]
    fn missing_samples() {
        let mut r = Reading::default();
        for v in [Some(2.), Some(6.), None] {
            r.record(v)
        }
        assert_eq!((r.now, r.sum / r.count as f64, r.peak), (None, 4., 6.));
    }
    #[test]
    fn live_monitor() {
        let mut monitor = Monitor::start(&Players::new());
        for _ in 0..2 {
            let sample = monitor
                .samples
                .recv_timeout(Duration::from_secs(10))
                .unwrap();
            eprintln!("sample {sample:?}");
            assert!(sample[1].is_some_and(|v| v > 0.));
            assert!(sample[3].is_some_and(|v| v > 0.));
            for ((_, _, r), value) in monitor.rows.iter_mut().zip(sample) {
                r.record(value)
            }
        }
        assert!(monitor.rows[0].2.now.is_some());
        let _ = egui::Context::default().run(Default::default(), |ctx| {
            egui::Modal::new(egui::Id::new("live-status")).show(ctx, |ui| {
                ui.set_width(555.);
                monitor.show(ui, &Players::new());
                assert!(ui.min_rect().width() <= 556., "{:?}", ui.min_rect());
            });
        });
    }
}
