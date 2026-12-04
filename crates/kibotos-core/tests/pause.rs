//! Pausing extraction and creation: nothing advances while paused, work
//! finishes after resuming, and cancelling ends a pause.

use std::sync::Arc;
use std::time::{Duration, Instant};

use kibotos_core::{Control, CreateFormat, CreateOptions, Error, MemorySink, OpenOptions};
use tempfile::TempDir;

/// A folder with enough data for many chunks.
fn data(dir: &std::path::Path) -> std::path::PathBuf {
    let base = dir.join("datos");
    std::fs::create_dir_all(&base).unwrap();
    for i in 0..8 {
        let bytes: Vec<u8> = (0..2_000_000u32).map(|x| (x.wrapping_mul(2_654_435_761) >> (i + 3)) as u8).collect();
        std::fs::write(base.join(format!("f{i}.bin")), bytes).unwrap();
    }
    base
}

fn wait_progress(ctl: &Control) {
    std::thread::sleep(Duration::from_millis(400));
    let _ = ctl.progress();
}

#[test]
fn extraction_waits_while_paused() {
    let dir = TempDir::new().unwrap();
    let base = data(dir.path());
    let archive = dir.path().join("a.zip");
    let opts = CreateOptions { format: CreateFormat::Zip, level: kibotos_core::Level::Store, ..Default::default() };
    kibotos_core::create(&archive, &[base], &opts, &Control::new()).unwrap();

    let ctl = Arc::new(Control::new());
    ctl.pause();
    let worker = {
        let (ctl, archive) = (ctl.clone(), archive.clone());
        std::thread::spawn(move || {
            let mut r = kibotos_core::open(&archive, &OpenOptions::default()).unwrap();
            let mut sink = MemorySink::new();
            r.extract_all(&mut sink, &ctl).map(|()| sink.files.len())
        })
    };
    wait_progress(&ctl);
    let before = ctl.progress().bytes_done;
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(ctl.progress().bytes_done, before, "nothing is written while paused");
    assert!(!worker.is_finished());
    ctl.resume();
    assert_eq!(worker.join().unwrap().unwrap(), 8);
}

#[test]
fn creation_waits_and_cancel_ends_pause() {
    let dir = TempDir::new().unwrap();
    let base = data(dir.path());
    for format in [CreateFormat::Zip, CreateFormat::SevenZip, CreateFormat::Tar(Some(kibotos_core::Codec::Zstd))] {
        let out = dir.path().join(format!("b.{}", format.extension()));
        let ctl = Arc::new(Control::new());
        ctl.pause();
        let worker = {
            let (ctl, base, out) = (ctl.clone(), base.clone(), out.clone());
            std::thread::spawn(move || {
                let opts = CreateOptions { format, ..Default::default() };
                kibotos_core::create(&out, &[base], &opts, &ctl)
            })
        };
        wait_progress(&ctl);
        let before = ctl.progress().bytes_done;
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(ctl.progress().bytes_done, before, "{format:?}: nothing is read while paused");
        assert!(!worker.is_finished(), "{format:?}");
        let t0 = Instant::now();
        ctl.cancel();
        let result = worker.join().unwrap();
        assert!(matches!(result, Err(Error::Cancelled)), "{format:?}: {result:?}");
        assert!(t0.elapsed() < Duration::from_secs(5), "{format:?}: cancel is prompt");
        assert!(!out.exists(), "{format:?}: no partial archive");
    }
}

#[test]
fn creation_finishes_after_resume() {
    let dir = TempDir::new().unwrap();
    let base = data(dir.path());
    let out = dir.path().join("c.7z");
    let ctl = Arc::new(Control::new());
    ctl.pause();
    let worker = {
        let (ctl, base, out) = (ctl.clone(), base.clone(), out.clone());
        std::thread::spawn(move || {
            let opts = CreateOptions { format: CreateFormat::SevenZip, level: kibotos_core::Level::Fast, ..Default::default() };
            kibotos_core::create(&out, &[base], &opts, &ctl)
        })
    };
    wait_progress(&ctl);
    assert!(!worker.is_finished());
    ctl.resume();
    let report = worker.join().unwrap().unwrap();
    assert_eq!(report.files, 8);
    let r = kibotos_core::open(&out, &OpenOptions::default()).unwrap();
    assert_eq!(r.entries().iter().filter(|e| !e.is_dir()).count(), 8);
}
