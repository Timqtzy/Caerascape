#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Display {
    pub id: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
#[test]
fn scene_resolution_follows_display() {
    let size = |w, h, cover| {
        Display {
            id: String::new(),
            x: 0,
            y: 0,
            w,
            h,
        }
        .scene_size(cover)
    };
    assert_eq!(size(1920, 1080, true), (1920, 1080));
    assert_eq!(size(3840, 2160, true), (3840, 2160));
    assert_eq!(size(2560, 1440, false), (2560, 1440));
    assert_eq!(size(3440, 1440, true), (3440, 1935));
    assert_eq!(size(3440, 1440, false), (2560, 1440));
    assert_eq!(size(0, 0, true), (1920, 1080));
}
impl Display {
    // The prepared scenes use a 16:9 camera. Cover crops that camera, while
    // fit letterboxes it. Keep pointer coordinates in the original logical space.
    pub fn scene_size(&self, cover: bool) -> (i32, i32) {
        if self.w <= 0 || self.h <= 0 {
            return (1920, 1080);
        }
        let x = self.w.div_euclid(16) + i32::from(self.w % 16 != 0);
        let y = self.h.div_euclid(9) + i32::from(self.h % 9 != 0);
        let units = if cover { x.max(y) } else { x.min(y) }.clamp(1, 512);
        (16 * units, 9 * units)
    }
    pub fn label(&self, i: usize) -> String {
        if self.id == "ALL" {
            return "All displays".into();
        }
        let title = if cfg!(windows) {
            format!("Display {}", i + 1)
        } else {
            self.id.clone()
        };
        if self.w > 0 {
            format!("{}    {} × {}", title, self.w, self.h)
        } else {
            title
        }
    }
}
pub fn discover() -> Vec<Display> {
    let mut out = enumerate();
    if out.is_empty() {
        out.push(Display {
            id: "ALL".into(),
            x: 0,
            y: 0,
            w: 0,
            h: 0,
        });
    }
    out
}
#[cfg(windows)]
fn enumerate() -> Vec<Display> {
    use windows_sys::Win32::{Foundation::*, Graphics::Gdi::*};
    unsafe extern "system" fn collect(m: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> i32 {
        unsafe {
            let mut info = MONITORINFOEXW::default();
            info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as _;
            if GetMonitorInfoW(m, &mut info.monitorInfo) != 0 {
                let b = info.monitorInfo.rcMonitor;
                let id = String::from_utf16_lossy(&info.szDevice)
                    .trim_end_matches('\0')
                    .to_owned();
                let list = &mut *(data as *mut Vec<Display>);
                list.push(Display {
                    id,
                    x: b.left,
                    y: b.top,
                    w: b.right - b.left,
                    h: b.bottom - b.top,
                });
            }
            1
        }
    }
    let mut list: Vec<Display> = Vec::new();
    unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(collect),
            &mut list as *mut _ as isize,
        );
    }
    list.sort_by_key(|d| (d.x, d.y));
    list
}
#[cfg(any(target_os = "linux", test))]
fn parse_x(line: &str) -> Option<Display> {
    let mut parts = line.split_whitespace();
    let id = parts.next()?.to_string();
    if parts.next()? != "connected" {
        return None;
    }
    let geom = parts.find(|g| g.contains('x') && g.contains('+'))?;
    let (w, tail) = geom.split_once('x')?;
    let mut coords = tail.split('+');
    Some(Display {
        id,
        w: w.parse().ok()?,
        h: coords.next()?.parse().ok()?,
        x: coords.next()?.parse().ok()?,
        y: coords.next()?.parse().ok()?,
    })
}
#[cfg(target_os = "linux")]
fn enumerate() -> Vec<Display> {
    use std::process::Command;
    // The GNOME extension mirrors a single stream across all monitors.
    if crate::gnome::session() {
        return vec![];
    }
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        let mut displays = vec![];
        for (cmd, args) in [
            ("wlr-randr", &["--json"][..]),
            ("swaymsg", &["-t", "get_outputs", "-r"][..]),
        ] {
            let Ok(o) = Command::new(cmd).args(args).output() else {
                continue;
            };
            let Ok(items) = serde_json::from_slice::<Vec<serde_json::Value>>(&o.stdout) else {
                continue;
            };
            for v in items {
                if v["enabled"].as_bool().or(v["active"].as_bool()) != Some(true) {
                    continue;
                }
                if let Some(id) = v["name"].as_str().filter(|s| !s.starts_with('-')) {
                    let mode = v["modes"]
                        .as_array()
                        .and_then(|m| m.iter().find(|s| s["current"] == true))
                        .unwrap_or(&v["current_mode"]);
                    displays.push(Display {
                        id: id.into(),
                        x: 0,
                        y: 0,
                        w: mode["width"].as_i64().unwrap_or(0) as _,
                        h: mode["height"].as_i64().unwrap_or(0) as _,
                    });
                }
            }
            if !displays.is_empty() {
                break;
            }
        }
        displays
    } else {
        Command::new("xrandr")
            .arg("--query")
            .output()
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .filter_map(parse_x)
                    .collect()
            })
            .unwrap_or_default()
    }
}
#[test]
fn x_geometry() {
    let a = parse_x("DP-2 connected primary 2560x1440+1920+10 (normal)").unwrap();
    assert_eq!((a.w, a.h, a.x, a.y), (2560, 1440, 1920, 10));
    assert!(parse_x("DP-3 disconnected").is_none());
}

#[cfg(windows)]
pub fn monitor_key(name: &str) -> Option<String> {
    use windows_sys::Win32::{
        Graphics::Gdi::*, UI::WindowsAndMessaging::EDD_GET_DEVICE_INTERFACE_NAME,
    };
    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let mut device = DISPLAY_DEVICEW {
        cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
        ..Default::default()
    };
    // A disconnected output may still occupy index zero.
    let mut index = 0;
    loop {
        if unsafe {
            EnumDisplayDevicesW(
                name.as_ptr(),
                index,
                &mut device,
                EDD_GET_DEVICE_INTERFACE_NAME,
            )
        } == 0
        {
            return None;
        }
        if device.StateFlags & DISPLAY_DEVICE_ACTIVE != 0 {
            break;
        }
        index += 1;
    }
    let end = device
        .DeviceID
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(device.DeviceID.len());
    (end > 0).then(|| String::from_utf16_lossy(&device.DeviceID[..end]))
}
