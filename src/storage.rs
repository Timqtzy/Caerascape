// Btrfs keeps the package byte-for-byte readable by Steam and Caerascape.
use std::{
    fs,
    path::Path,
    process::Command,
    sync::mpsc::{self, Receiver},
};

pub fn start(
    path: std::path::PathBuf,
    title: String,
    ctx: eframe::egui::Context,
) -> Receiver<String> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let result = match compress(&path) {
            Ok(()) => format!(
                "{title} · Btrfs compression finished. File size shown by Steam stays the same."
            ),
            Err(err) => format!("{title} · {err}"),
        };
        let _ = tx.send(result);
        ctx.request_repaint();
    });
    rx
}

fn compress(path: &Path) -> Result<(), String> {
    if !fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
        || !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("pkg"))
    {
        return Err("Select a regular Workshop scene package.".into());
    }
    let path = path.canonicalize().map_err(|e| e.to_string())?;
    let output = Command::new("btrfs")
        .args(["filesystem", "defragment", "-czstd", "-f"])
        .arg(path)
        .output()
        .map_err(|e| format!("Cannot run btrfs. Check that btrfs-progs is installed. {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "Compression needs a writable Btrfs file. {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_directory_and_non_package() {
        assert!(compress(Path::new("src")).is_err());
        assert!(compress(Path::new("Cargo.toml")).is_err());
    }

    #[test]
    #[ignore = "requires a local package and target/ on Btrfs"]
    fn compress_copy() {
        use std::io::Read;
        let source = std::env::var_os("CAERASCAPE_TEST_PKG").unwrap();
        let path = std::path::PathBuf::from(format!("target/test-{}.pkg", std::process::id()));
        let mut original = fs::File::open(source).unwrap();
        let mut copy = fs::File::create_new(&path).unwrap();
        let mut buf = vec![0u8; 1024 * 1024];
        use std::io::Write;
        loop {
            let n = original.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            copy.write_all(&buf[..n]).unwrap();
        }
        copy.sync_all().unwrap();
        drop(copy);
        compress(&path).unwrap();
        use std::io::Seek;
        original.rewind().unwrap();
        let mut compressed = fs::File::open(&path).unwrap();
        assert_eq!(
            original.metadata().unwrap().len(),
            compressed.metadata().unwrap().len()
        );
        let mut check = vec![0; buf.len()];
        loop {
            let n = original.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            compressed.read_exact(&mut check[..n]).unwrap();
            assert!(buf[..n] == check[..n]);
        }
        crate::scene::Scene::load(&path).unwrap();
        fs::remove_file(path).unwrap();
    }
}
