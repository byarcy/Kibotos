//! A cancelled extraction never leaves a truncated file under a real name,
//! keeps the file it was replacing, and reports what it created so it can
//! be undone.

use std::sync::Arc;
use std::time::Duration;

use kibotos_core::{Control, CreateFormat, CreateOptions, DiskSink, Error, Level, OpenOptions, Overwrite};
use tempfile::TempDir;

const BIG: usize = 24 << 20;

/// datos/{pequeño.txt, grande1.bin, grande2.bin, sub/otro.txt}, stored (so
/// extraction is quick but still many chunks per large file).
fn archive(dir: &std::path::Path) -> std::path::PathBuf {
    let base = dir.join("datos");
    std::fs::create_dir_all(base.join("sub")).unwrap();
    std::fs::write(base.join("pequeño.txt"), b"hola").unwrap();
    std::fs::write(base.join("sub/otro.txt"), b"otro").unwrap();
    for name in ["grande1.bin", "grande2.bin"] {
        let data: Vec<u8> = (0..BIG as u32).map(|x| (x.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
        std::fs::write(base.join(name), data).unwrap();
    }
    let out = dir.join("a.zip");
    let opts = CreateOptions { format: CreateFormat::Zip, level: Level::Store, ..Default::default() };
    kibotos_core::create(&out, &[base], &opts, &Control::new()).unwrap();
    out
}

/// Extracts into `dest`, pausing once `stop_at` bytes are written (in the
/// middle of the first large file), runs `while_paused`, then cancels.
fn extract_and_cancel(archive: &std::path::Path, dest: &std::path::Path, stop_at: u64, while_paused: impl FnOnce()) -> kibotos_core::ExtractReport {
    let ctl = Arc::new(Control::new());
    let watcher = {
        let ctl = ctl.clone();
        std::thread::spawn(move || {
            while ctl.progress().bytes_done < stop_at {
                std::thread::sleep(Duration::from_millis(1));
            }
            ctl.pause();
        })
    };
    let worker = {
        let (ctl, archive, dest) = (ctl.clone(), archive.to_owned(), dest.to_owned());
        std::thread::spawn(move || {
            let mut r = kibotos_core::open(&archive, &OpenOptions::default()).unwrap();
            let mut sink = DiskSink::new(&dest).overwrite(Overwrite::Always);
            let res = r.extract_all(&mut sink, &ctl);
            (res, sink.close().unwrap())
        })
    };
    watcher.join().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    while_paused();
    ctl.cancel();
    let (res, report) = worker.join().unwrap();
    assert!(matches!(res, Err(Error::Cancelled)), "{res:?}");
    report
}

#[test]
fn large_file_is_never_left_truncated_under_its_name() {
    let dir = TempDir::new().unwrap();
    let zip = archive(dir.path());
    let dest = dir.path().join("salida");
    let report = extract_and_cancel(&zip, &dest, (BIG / 3) as u64, || {
        // Mid-file: only the temporary name exists.
        let names: Vec<String> = walk(&dest);
        assert!(names.iter().any(|n| n.ends_with(".kibotos-part")), "{names:?}");
        assert!(!names.iter().any(|n| n.ends_with("grande1.bin")), "{names:?}");
    });
    let names = walk(&dest);
    assert!(!names.iter().any(|n| n.contains(".kibotos-part")), "temporary file removed: {names:?}");
    assert!(!names.iter().any(|n| n.ends_with("grande1.bin") || n.ends_with("grande2.bin")), "{names:?}");
    // What was created is reported, and only that.
    for f in &report.created_files {
        assert!(f.exists(), "{f:?}");
        assert!(f.starts_with(&dest));
    }
    assert!(report.created_dirs.first().is_some_and(|d| *d == dest), "{:?}", report.created_dirs);
}

#[test]
fn replaced_file_survives_a_cancel() {
    let dir = TempDir::new().unwrap();
    let zip = archive(dir.path());
    let dest = dir.path().join("salida");
    std::fs::create_dir_all(dest.join("datos")).unwrap();
    let old = dest.join("datos").join("grande1.bin");
    std::fs::write(&old, b"version anterior").unwrap();
    let report = extract_and_cancel(&zip, &dest, (BIG / 3) as u64, || {});
    assert_eq!(std::fs::read(&old).unwrap(), b"version anterior", "the old file is intact");
    assert!(!report.created_files.contains(&old), "an existing file is never reported as created");
    assert!(!report.created_dirs.iter().any(|d| *d == dest || *d == dest.join("datos")), "existing folders are not ours");
}

#[test]
fn complete_extraction_has_no_temporary_files() {
    let dir = TempDir::new().unwrap();
    let zip = archive(dir.path());
    let dest = dir.path().join("salida");
    let mut r = kibotos_core::open(&zip, &OpenOptions::default()).unwrap();
    let mut sink = DiskSink::new(&dest);
    r.extract_all(&mut sink, &Control::new()).unwrap();
    let report = sink.close().unwrap();
    let names = walk(&dest);
    assert!(!names.iter().any(|n| n.contains(".kibotos-part")), "{names:?}");
    assert_eq!(std::fs::metadata(dest.join("datos/grande2.bin")).unwrap().len(), BIG as u64);
    assert_eq!(report.created_files.len(), 4);
}

fn walk(dir: &std::path::Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p.clone());
            }
            out.push(p.to_string_lossy().into_owned());
        }
    }
    out
}
