use crate::media::{TYPES, ext};
use std::{
    fs,
    path::{Path, PathBuf},
};
pub const URL: &str = "https://steamcommunity.com/app/431960/workshop/";
#[derive(Clone)]
pub struct Item {
    pub id: String,
    pub title: String,
    pub kind: String,
    pub preview: Option<PathBuf>,
    pub media: Option<PathBuf>,
    pub project: PathBuf,
}
pub fn default_roots() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(base) = std::env::var_os("ProgramFiles(x86)") {
        dirs.push(PathBuf::from(base).join("Steam"));
    }
    if let Some(home) = std::env::var_os("HOME") {
        for part in [
            ".local/share/Steam",
            ".steam/steam",
            ".var/app/com.valvesoftware.Steam/.local/share/Steam",
        ] {
            dirs.push(PathBuf::from(&home).join(part));
        }
    }
    let mut roots = vec![];
    for dir in dirs {
        let apps = dir.join("steamapps");
        roots.push(apps.join("workshop/content/431960"));
        if let Ok(vdf) = fs::read_to_string(apps.join("libraryfolders.vdf")) {
            for line in vdf.lines() {
                let mut fields = line.split('"');
                if fields.nth(1) == Some("path")
                    && let Some(path) = fields.nth(1)
                {
                    let base = PathBuf::from(path.replace(r"\\", r"\"));
                    if base.is_absolute() {
                        roots.push(base.join("steamapps/workshop/content/431960"));
                    }
                }
            }
        }
    }
    roots
}
pub fn root(folder: &Path) -> Option<PathBuf> {
    for rel in [
        "steamapps/workshop/content/431960",
        "workshop/content/431960",
        "431960",
        "",
    ] {
        let p = folder.join(rel);
        if p.is_dir()
            && (p.ends_with("431960")
                || p.join("project.json").is_file()
                || fs::read_dir(&p)
                    .ok()?
                    .flatten()
                    .any(|d| d.path().join("project.json").is_file()))
        {
            return Some(p);
        }
    }
    None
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
    let id = dir.file_name()?.to_str()?.to_owned();
    if id.parse::<u64>().is_err() {
        return None;
    }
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
            id.clone()
        } else {
            field("title").to_string()
        },
        kind,
        preview,
        media,
        project,
        id,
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
pub fn scan(extra: &[PathBuf]) -> Vec<Item> {
    let mut items = std::collections::BTreeMap::new();
    for root in default_roots()
        .into_iter()
        .chain(extra.iter().cloned())
        .chain(portable())
    {
        let mut add = |path: &Path| {
            if let Some(i) = parse(path) {
                items.insert(i.id.clone(), i);
            }
        };
        if root.join("project.json").is_file() {
            add(&root);
        } else if let Ok(dirs) = fs::read_dir(root) {
            for d in dirs.flatten() {
                add(&d.path());
            }
        }
    }
    items.into_values().collect()
}
#[test]
fn workshop_formats() {
    let root = std::env::temp_dir().join(format!("caerascape-test-{}", std::process::id()));
    let dir = root.join("123456");
    fs::create_dir_all(&dir).unwrap();
    let p = dir.join("project.json");
    fs::write(dir.join("clip.mp4"), []).unwrap();
    fs::write(&p, r#"{"title":"Ocean","file":"clip.mp4","type":"Video"}"#).unwrap();
    assert!(parse(&dir).unwrap().media.is_some());
    fs::write(&p, r#"{"type":"Web","file":"clip.mp4"}"#).unwrap();
    assert!(parse(&dir).unwrap().media.is_none());
    assert!(local(&dir, "../123456/clip.mp4").is_none());
    fs::remove_file(p).unwrap();
    fs::remove_file(dir.join("clip.mp4")).unwrap();
    fs::remove_dir(dir).unwrap();
    fs::remove_dir(root).unwrap();
}
#[test]
#[ignore = "checks local Steam installation"]
fn installed() {
    let items = scan(&[]);
    println!(
        "{} items, {} previews, {} playable",
        items.len(),
        items.iter().filter(|i| i.preview.is_some()).count(),
        items.iter().filter(|i| i.media.is_some()).count()
    );
    assert!(!items.is_empty());
    if !portable().is_empty() {
        assert_eq!(
            items
                .iter()
                .filter(|x| x.project.starts_with(&portable()[0])
                    && x.media.as_ref().is_some_and(|p| crate::live(p)))
                .count(),
            14
        );
    }
}
