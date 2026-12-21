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
pub const SUBSCRIPTIONS: &str =
    "https://steamcommunity.com/my/myworkshopfiles/?appid=431960&browsefilter=mysubscriptions";

#[derive(Default, PartialEq)]
pub struct Steam {
    pub libraries: Vec<PathBuf>,

    changes: Vec<Option<std::time::SystemTime>>,
}

pub fn steam() -> Steam {
    let mut dirs = Vec::new();
    if let Some(base) = std::env::var_os("ProgramFiles(x86)") {
        dirs.push(PathBuf::from(base).join("Steam"));
    }
    if let Some(home) = std::env::var_os("HOME") {
        if let Some(data) = std::env::var_os("XDG_DATA_HOME") {
            dirs.push(PathBuf::from(data).join("Steam"));
        }
        for part in [
            ".steam/root",
            ".var/app/com.valvesoftware.Steam/data/Steam",
            "snap/steam/common/.local/share/Steam",
            ".local/share/Steam",
            ".steam/steam",
            ".var/app/com.valvesoftware.Steam/.local/share/Steam",
        ] {
            dirs.push(PathBuf::from(&home).join(part));
        }
    }
    discover(dirs)
}

fn discover(dirs: Vec<PathBuf>) -> Steam {
    let mut libraries = std::collections::BTreeSet::new();
    for dir in dirs
        .into_iter()
        .filter_map(|d| d.canonicalize().ok())
        .collect::<std::collections::BTreeSet<_>>()
    {
        let apps = dir.join("steamapps");
        if apps.is_dir() {
            libraries.insert(apps.clone());
        }
        for file in [
            apps.join("libraryfolders.vdf"),
            dir.join("config/libraryfolders.vdf"),
        ] {
            let Ok(vdf) = fs::read_to_string(file) else {
                continue;
            };
            for line in vdf.lines() {
                let mut fields = line.split('"');
                if fields.nth(1) == Some("path")
                    && let Some(path) = fields.nth(1)
                {
                    let base = PathBuf::from(path.replace(r"\\", r"\"));
                    if base.is_absolute()
                        && let Ok(apps) = base.join("steamapps").canonicalize()
                    {
                        libraries.insert(apps);
                    }
                }
            }
        }
    }
    let mut steam = Steam::default();
    steam
        .changes
        .push(local_root().metadata().and_then(|m| m.modified()).ok());
    for apps in libraries {
        let content = apps.join("workshop/content/431960");
        for path in [&content, &apps.join("workshop/appworkshop_431960.acf")] {
            steam
                .changes
                .push(path.metadata().and_then(|m| m.modified()).ok());
        }
        steam.libraries.push(content);
    }
    steam
}

pub fn local_root() -> PathBuf {
    crate::media::data_dir().join("Workshop")
}

// Keep only item IDs. Saved Steam pages can contain private account information.
pub fn subscription_ids(input: &str) -> std::collections::BTreeSet<u64> {
    let links = regex::Regex::new(
        r#"(?i)/(?:sharedfiles|workshop)/filedetails/\?id=([0-9]+)(?:[&#"'\s<]|$)"#,
    )
    .unwrap();
    let mut ids = std::collections::BTreeSet::new();
    for link in links.captures_iter(input) {
        if let Ok(id) = link[1].parse::<u64>()
            && id > 0
        {
            ids.insert(id);
        }
    }
    if !input.contains('<') {
        for token in input.split(|c: char| c.is_whitespace() || c == ',') {
            if let Ok(id) = token.parse::<u64>()
                && id > 0
            {
                ids.insert(id);
            }
        }
    }
    ids
}

pub fn read_subscriptions(path: &Path) -> std::io::Result<String> {
    use std::io::Read;
    let mut input = String::new();
    fs::File::open(path)?
        .take(16_777_217)
        .read_to_string(&mut input)?;
    if input.len() > 16_777_216 {
        return Err(std::io::Error::other("Subscription file exceeds 16 MiB"));
    }
    Ok(input)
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
    let folder = dir.file_name()?.to_str()?;
    let id = if folder.parse::<u64>().is_ok() {
        folder.to_owned()
    } else {
        format!("local:{}", dir.canonicalize().ok()?.display())
    };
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
#[cfg(test)]
pub fn scan(extra: &[PathBuf]) -> Vec<Item> {
    scan_roots(&steam().libraries, &[extra, &portable()].concat())
}

pub fn scan_roots(roots: &[PathBuf], extra: &[PathBuf]) -> Vec<Item> {
    let mut items = std::collections::BTreeMap::new();
    for root in roots.iter().chain(extra) {
        let mut add = |path: &Path| {
            if let Some(i) = parse(path) {
                items.insert(i.id.clone(), i);
            }
        };
        if root.join("project.json").is_file() {
            add(root);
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

#[test]
fn steam_library_download_and_removal() {
    let temp = std::env::temp_dir().join(format!("caerascape-steam-{}", std::process::id()));
    let client = temp.join("Steam");
    let second = temp.join("External Library");
    let apps = second.join("steamapps");
    fs::create_dir_all(client.join("config")).unwrap();
    fs::create_dir_all(client.join("steamapps")).unwrap();
    fs::create_dir_all(&apps).unwrap();
    let vdf = format!("\t\"path\"\t\t\"{}\"\n", second.display());
    fs::write(client.join("config/libraryfolders.vdf"), &vdf).unwrap();
    let check = || discover(vec![client.clone(), client.clone()]);
    let empty = check();
    assert_eq!(empty.libraries.len(), 2);

    fs::write(client.join("steamapps/libraryfolders.vdf"), vdf).unwrap();
    assert!(check() == empty);

    let installed = check();

    let content = apps.join("workshop/content/431960");
    let item = content.join("987654321012");
    fs::create_dir_all(&item).unwrap();
    fs::write(
        item.join("project.json"),
        r#"{"title":"Ocean","type":"Video","file":"clip.mp4"}"#,
    )
    .unwrap();
    fs::write(item.join("clip.mp4"), []).unwrap();
    let downloaded = check();
    assert!(downloaded != installed);
    let ocean = |steam: &Steam| {
        scan_roots(&steam.libraries, &[])
            .into_iter()
            .find(|i| i.id == "987654321012")
    };
    assert!(ocean(&downloaded).unwrap().media.is_some());
    fs::remove_dir_all(item).unwrap();
    fs::write(apps.join("workshop/appworkshop_431960.acf"), "").unwrap();
    let removed = check();
    assert!(removed != downloaded);
    assert!(ocean(&removed).is_none());
    fs::remove_dir_all(temp).unwrap();
}

#[test]
fn import_workshop_links() {
    let page = r#"<a href="https://steamcommunity.com/sharedfiles/filedetails/?id=1234&amp;x=1"> 999 </a>
    <a href="/workshop/filedetails/?id=1234">Duplicate</a>
    <a href="/sharedfiles/filedetails/?id=4567">Another</a>"#;
    assert_eq!(subscription_ids(page), [1234, 4567].into());
    assert_eq!(
        subscription_ids("1234, 1234\n4567 0 -4 9999999999999999999999999"),
        [1234, 4567].into()
    );
    assert!(
        subscription_ids("https://steamcommunity.com/my/myworkshopfiles/?appid=431960").is_empty()
    );
}

#[test]
fn standalone_project_without_steam() {
    let root = std::env::temp_dir().join(format!("caerascape-local-{}", std::process::id()));
    let dir = root.join("Sunrise by the lake");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("project.json"),
        r#"{"file":"lake.png","type":"Image"}"#,
    )
    .unwrap();
    fs::write(dir.join("lake.png"), []).unwrap();
    let items = scan_roots(&[], std::slice::from_ref(&root));
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].title, "Sunrise by the lake");
    assert_eq!(items[0].media, Some(dir.join("lake.png")));
    fs::remove_dir_all(root).unwrap();
}
