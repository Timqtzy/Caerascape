use crate::media::{TYPES, ext};
use std::{
    fs,
    path::{Path, PathBuf},
};
#[derive(Clone, PartialEq)]
pub struct Item {
    pub title: String,
    pub path: PathBuf,
    pub preview: Option<PathBuf>,
    modified: Option<std::time::SystemTime>,
}

pub fn default_folder() -> PathBuf {
    let home = std::env::home_dir().unwrap_or_else(crate::media::data_dir);
    #[cfg(target_os = "linux")]
    {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".config"));
        if let Ok(text) = fs::read_to_string(config.join("user-dirs.dirs"))
            && let Some(value) = text
                .lines()
                .find_map(|line| line.trim().strip_prefix("XDG_PICTURES_DIR="))
        {
            let path = PathBuf::from(
                value
                    .trim_matches('"')
                    .replace("$HOME", &home.to_string_lossy()),
            );
            if path.is_absolute() && path != home {
                return path.join("Wallpaper");
            }
        }
    }
    #[cfg(windows)]
    unsafe {
        use windows::Win32::{
            System::Com::CoTaskMemFree,
            UI::Shell::{FOLDERID_Pictures, KF_FLAG_DEFAULT, SHGetKnownFolderPath},
        };
        if let Ok(p) = SHGetKnownFolderPath(&FOLDERID_Pictures, KF_FLAG_DEFAULT, None) {
            let path = PathBuf::from(p.to_string().unwrap_or_default());
            CoTaskMemFree(Some(p.0.cast()));
            if path.is_absolute() {
                return path.join("Wallpaper");
            }
        }
    }
    home.join("Pictures").join("Wallpaper")
}
fn local(folder: &Path, s: &str) -> Option<PathBuf> {
    let normalized = s.replace('\\', "/");
    if normalized.contains(':')
        || normalized.starts_with('/')
        || normalized.split('/').any(|s| s == "..")
    {
        return None;
    }
    let p = folder.join(normalized);
    if p.is_file()
        && p.canonicalize()
            .ok()?
            .starts_with(folder.canonicalize().ok()?)
    {
        Some(p)
    } else {
        None
    }
}
fn parse(dir: &Path) -> Option<Item> {
    let folder = dir.file_name()?.to_str()?;
    let project = dir.join("project.json");
    if project.metadata().ok()?.len() > 4_000_000 {
        return None;
    }
    let raw = fs::read_to_string(&project).ok()?;
    let v: serde_json::Value = serde_json::from_str(raw.trim_start_matches('\u{feff}')).ok()?;
    let field = |key: &str| v[key].as_str().unwrap_or("");
    let kind = field("type").to_lowercase();
    let media = if crate::bridge::is_project(&project) {
        Some(project.clone())
    } else if kind == "scene" {
        local(dir, "scene.pkg")
    } else if matches!(kind.as_str(), "video" | "image" | "gif") {
        local(dir, field("file")).filter(|p| TYPES.contains(&ext(p).as_str()))
    } else {
        None
    };
    let preview = [
        "cover.png",
        field("preview"),
        "preview.jpg",
        "preview.gif",
        "preview.png",
    ]
    .into_iter()
    .find_map(|p| {
        local(dir, p).filter(|f| matches!(ext(f).as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp"))
    });
    Some(Item {
        title: if field("title").is_empty() {
            folder.to_owned()
        } else {
            field("title").to_string()
        },
        modified: project.metadata().ok()?.modified().ok(),
        preview,
        path: media?,
    })
}
pub fn portable() -> Vec<PathBuf> {
    #[cfg(test)]
    if Path::new("Caerascape-Native/Collection").is_dir() {
        return vec![PathBuf::from("Caerascape-Native/Collection")];
    }
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|p| p.join("Collection")))
        .filter(|d| d.is_dir())
        .into_iter()
        .collect()
}

// Never descend into a prepared project's textures or follow directory links.
pub fn scan(root: &Path) -> std::io::Result<Vec<Item>> {
    let mut items = Vec::new();
    let mut dirs = vec![root.to_owned()];
    while let Some(dir) = dirs.pop() {
        if let Some(item) = parse(&dir) {
            items.push(item);
            continue;
        }
        let entries = match fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if dir == root => return Err(e),
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            if kind.is_dir() {
                dirs.push(path);
            } else if kind.is_file() && TYPES.contains(&ext(&path).as_str()) {
                items.push(Item {
                    title: crate::media::name(&path),
                    path,
                    preview: None,
                    modified: entry.metadata().ok().and_then(|m| m.modified().ok()),
                });
            }
        }
    }
    items.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(items)
}

#[test]
fn reads_nested_media_and_keeps_project_assets_private() {
    let root = std::env::temp_dir().join(format!("caerascape-library-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    fs::create_dir(root.join("art")).unwrap();
    fs::create_dir(root.join("scene")).unwrap();
    for f in [
        "art/Photo.JPG",
        "skip.txt",
        "scene/texture.png",
        "scene/scene.pkg",
        "clip.mp4",
    ] {
        fs::write(root.join(f), []).unwrap();
    }
    fs::write(
        root.join("scene/project.json"),
        r#"{"title":"My scene","type":"scene"}"#,
    )
    .unwrap();
    let items = scan(&root).unwrap();
    assert_eq!(
        items.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(),
        ["Photo", "clip", "My scene"]
    );
    fs::remove_file(root.join("clip.mp4")).unwrap();
    assert_eq!(scan(&root).unwrap().len(), 2);
    fs::remove_dir_all(&root).unwrap();
    assert!(scan(&root).is_err());
}

#[cfg(test)]
pub fn fixtures() -> PathBuf {
    let original = PathBuf::from("Caerascape-Native");
    if original.join("Collection").is_dir() {
        original
    } else {
        default_folder()
    }
}
