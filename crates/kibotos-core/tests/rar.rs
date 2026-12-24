//! RAR archives through the unRAR library: what a new version of the library
//! must keep doing.
#![cfg(windows)]

use std::path::{Path, PathBuf};

use kibotos_core::{Control, Error, MemorySink, OpenOptions, Result};
use tempfile::TempDir;

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)).unwrap()
}

fn save(dir: &TempDir, name: &str, data: &[u8]) -> PathBuf {
    let path = dir.path().join(name);
    std::fs::write(&path, data).unwrap();
    path
}

fn read_all(path: &Path) -> Result<MemorySink> {
    let mut sink = MemorySink::new();
    kibotos_core::open(path, &OpenOptions::default())?.extract_all(&mut sink, &Control::new())?;
    Ok(sink)
}

/// `version.rar` with a wrong byte in the data of its only file.
fn damaged() -> Vec<u8> {
    let mut data = fixture("version.rar");
    let at = data.len() - 10;
    data[at] ^= 0xFF;
    data
}

#[test]
fn a_cut_end_mark_does_not_spoil_the_last_file() {
    let dir = TempDir::new().unwrap();
    let data = fixture("solid.rar");
    read_all(&save(&dir, "cut.rar", &data[..data.len() - 3])).unwrap();
}

#[test]
fn a_damaged_archive_does_not_affect_others_open_at_the_same_time() {
    let dir = TempDir::new().unwrap();
    let good = save(&dir, "good.rar", &fixture("version.rar"));
    let bad = save(&dir, "bad.rar", &damaged());
    std::thread::scope(|s| {
        for _ in 0..2 {
            s.spawn(|| (0..300).for_each(|_| assert!(matches!(read_all(&bad), Err(Error::Corrupt(_))))));
            s.spawn(|| (0..300).for_each(|_| drop(read_all(&good).unwrap())));
        }
    });
}

#[test]
fn an_archive_open_for_writing_elsewhere_can_be_read() {
    let dir = TempDir::new().unwrap();
    let path = save(&dir, "busy.rar", &fixture("version.rar"));
    let _writer = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    read_all(&path).unwrap();
}

/// Data that says it continues a previous file when there is none. Older
/// versions of unRAR decompressed it with whatever state they had.
#[test]
fn a_solid_file_without_a_previous_one_is_refused() {
    let mut data = fixture("version.rar");
    data[23] |= 0x10; // The "solid" flag of the file header.
    let mut crc = flate2::Crc::new();
    crc.update(&data[22..59]);
    data[20..22].copy_from_slice(&(crc.sum() as u16).to_le_bytes());
    let dir = TempDir::new().unwrap();
    let err = read_all(&save(&dir, "solid.rar", &data)).err();
    assert!(matches!(err, Some(Error::Corrupt(_))), "{err:?}");
}
