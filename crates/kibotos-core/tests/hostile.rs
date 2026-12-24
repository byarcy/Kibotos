//! Archives made to harm or to mislead: each test is a case that used to
//! lose data, read files it should not, or take the program down.

use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use kibotos_core::{
    ArchiveReader, Conflict, Control, DiskSink, Error, Limits, MemorySink, OpenOptions, Overwrite, Result, SkipReason, UnsafeReason,
};
use tempfile::TempDir;

fn open(path: &Path) -> Result<Box<dyn ArchiveReader>> {
    kibotos_core::open(path, &OpenOptions::default())
}

fn read_all(path: &Path) -> Result<MemorySink> {
    let mut sink = MemorySink::new();
    open(path)?.extract_all(&mut sink, &Control::new())?;
    Ok(sink)
}

fn zip(path: &Path, files: &[(&str, &[u8])]) {
    let mut z = zip::ZipWriter::new(File::create(path).unwrap());
    for (name, data) in files {
        z.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(data).unwrap();
    }
    z.finish().unwrap();
}

fn tar_header(name: &str, size: u64) -> tar::Header {
    let mut h = tar::Header::new_gnu();
    h.set_path(name).unwrap();
    h.set_size(size);
    h.set_mode(0o644);
    h.set_cksum();
    h
}

fn tar(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut b = tar::Builder::new(Vec::new());
    for (name, data) in files {
        b.append(&tar_header(name, data.len() as u64), *data).unwrap();
    }
    b.into_inner().unwrap()
}

fn gzip(mut data: impl Read) -> Vec<u8> {
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    std::io::copy(&mut data, &mut e).unwrap();
    e.finish().unwrap()
}

// ------------------------------------------------------------- names

/// Windows holds one file for "README" and "readme": the second one must go
/// through the overwrite question, not silently destroy the first.
#[cfg(windows)]
#[test]
fn names_that_clash_on_disk_are_a_conflict() {
    let dir = TempDir::new().unwrap();
    let p = dir.path().join("a.zip");
    // Two sizes: written by the pool, and streamed.
    for len in [10, 400_000] {
        zip(&p, &[("d/README", &vec![b'A'; len]), ("d/readme", &vec![b'B'; len])]);
        for (answer, winner, files) in [(Conflict::Skip, b'A', 1), (Conflict::Replace, b'B', 2)] {
            let dest = dir.path().join(format!("out-{len}-{files}"));
            let asked = Arc::new(AtomicUsize::new(0));
            let count = Arc::clone(&asked);
            let mut sink = DiskSink::new(&dest).overwrite(Overwrite::Ask).on_conflict(Box::new(move |path, _| {
                assert!(path.exists(), "the first file must be on disk when asking");
                count.fetch_add(1, Ordering::Relaxed);
                answer
            }));
            open(&p).unwrap().extract_all(&mut sink, &Control::new()).unwrap();
            let report = sink.close().unwrap();
            assert_eq!(asked.load(Ordering::Relaxed), 1);
            assert_eq!(report.files, files);
            assert_eq!(report.created_files.len(), 1);
            assert_eq!(std::fs::read(dest.join("d/README")).unwrap(), vec![winner; len]);
        }
    }
}

/// A tar that was added to holds the same path twice, and the last one is
/// the good one. That is not a conflict to ask about.
#[test]
fn repeated_tar_paths_keep_the_last_one() {
    let dir = TempDir::new().unwrap();
    let p = dir.path().join("a.tar");
    for len in [10, 400_000] {
        let (old, new) = (vec![b'1'; len], vec![b'2'; len]);
        std::fs::write(&p, tar(&[("notes.txt", &old), ("other.txt", b"x"), ("notes.txt", &new)])).unwrap();
        let dest = dir.path().join(format!("out-{len}"));
        let mut sink = DiskSink::new(&dest).overwrite(Overwrite::Ask).on_conflict(Box::new(|p, _| panic!("asked about {p:?}")));
        open(&p).unwrap().extract_all(&mut sink, &Control::new()).unwrap();
        let report = sink.close().unwrap();
        assert_eq!(std::fs::read(dest.join("notes.txt")).unwrap(), new);
        // Once: undoing the extraction must not find it missing.
        assert_eq!(report.created_files.len(), 2);
    }
}

#[test]
fn names_too_long_are_skipped_one_by_one() {
    let dir = TempDir::new().unwrap();
    let p = dir.path().join("a.zip");
    let long = "n".repeat(300);
    let deep = format!("{}x.txt", "d/".repeat(5000));
    // 250 characters fit, but not with the suffix of the temporary name.
    let tight = format!("{}.bin", "t".repeat(246));
    zip(&p, &[("first.txt", b"1"), (&long, b"2"), (&deep, b"3"), (&tight, &vec![7; 400_000]), ("last.txt", b"4")]);
    let dest = dir.path().join("out");
    let mut sink = DiskSink::new(&dest);
    open(&p).unwrap().extract_all(&mut sink, &Control::new()).unwrap();
    let report = sink.close().unwrap();
    assert_eq!(report.files, 3);
    assert_eq!(report.skipped.len(), 2);
    assert!(report.skipped.iter().all(|s| s.reason == SkipReason::Unsafe(UnsafeReason::TooLong)));
    assert_eq!(std::fs::read_dir(&dest).unwrap().count(), 3);
}

/// When a write fails, what was already written must still be reported, or
/// it could not be undone.
#[test]
fn a_failed_extraction_reports_what_it_wrote() {
    let dir = TempDir::new().unwrap();
    let p = dir.path().join("a.zip");
    zip(&p, &[("a.txt", b"1"), ("blocked.txt", b"2")]);
    let dest = dir.path().join("out");
    // A folder with the name of a file: writing it fails.
    std::fs::create_dir_all(dest.join("blocked.txt")).unwrap();
    let mut sink = DiskSink::new(&dest);
    let extracted = open(&p).unwrap().extract_all(&mut sink, &Control::new());
    let (report, closed) = sink.close_with_report();
    assert!(extracted.is_err() || closed.is_err());
    assert!(report.created_files.contains(&dest.join("a.txt")));
}

// --------------------------------------------------------------- tar

#[test]
fn cut_archives_are_errors_not_short_files() {
    let dir = TempDir::new().unwrap();
    let data = vec![9u8; 1 << 20];
    let mut bytes = tar(&[("photo.raw", &data)]);
    bytes.truncate(512 + 600_000);
    let p = dir.path().join("cut.tar");
    std::fs::write(&p, &bytes).unwrap();
    let dest = dir.path().join("out");
    let mut sink = DiskSink::new(&dest);
    let err = open(&p).and_then(|mut r| r.extract_all(&mut sink, &Control::new())).unwrap_err();
    assert!(matches!(err, Error::Corrupt(_)), "{err:?}");
    drop(sink);
    assert!(!dest.join("photo.raw").exists());
    assert!(!dest.join("photo.raw.kibotos-part").exists());
}

/// A record with a long name is read into memory whole. A few KB of gzip
/// can hold one of many GB.
#[test]
fn huge_tar_metadata_is_refused() {
    let dir = TempDir::new().unwrap();
    let mut h = tar_header("././@LongLink", 256 << 20);
    h.set_entry_type(tar::EntryType::GNULongName);
    h.set_cksum();
    let p = dir.path().join("bomb.tar.gz");
    std::fs::write(&p, gzip(h.as_bytes().chain(std::io::repeat(b'a').take(64 << 20)))).unwrap();
    let err = open(&p).err().expect("must be refused");
    assert!(matches!(&err, Error::Corrupt(m) if m.contains("too large")), "{err:?}");

    // A long name of a normal size still works.
    let long = format!("{}end.txt", "folder/".repeat(400));
    let mut b = tar::Builder::new(Vec::new());
    let mut h = tar_header("x", 2);
    b.append_data(&mut h, &long, &b"ok"[..]).unwrap();
    std::fs::write(&p, gzip(&b.into_inner().unwrap()[..])).unwrap();
    assert_eq!(read_all(&p).unwrap().files[&long], b"ok");
}

/// Data that is skipped while listing must not count as metadata.
#[test]
fn large_files_in_a_compressed_tar_are_listed() {
    let dir = TempDir::new().unwrap();
    let p = dir.path().join("a.tar.gz");
    let size = 40u64 << 20;
    let (head, tail) = (tar_header("big.bin", size), tar(&[("after.txt", b"x")]));
    std::fs::write(&p, gzip(head.as_bytes().chain(std::io::repeat(0).take(size)).chain(&tail[..]))).unwrap();
    let r = open(&p).unwrap();
    let listed: Vec<_> = r.entries().iter().map(|e| (&*e.path, e.size)).collect();
    assert_eq!(listed, [("big.bin", Some(size)), ("after.txt", Some(1))]);
}

#[test]
fn a_compressed_tar_is_not_listed_twice() {
    let dir = TempDir::new().unwrap();
    let p = dir.path().join("a.tar.gz");
    std::fs::write(&p, gzip(&tar(&[("a.txt", b"one"), ("b.txt", b"two")])[..])).unwrap();
    let r = open(&p).unwrap();
    let mut copy = r.duplicate().expect("a tar can be duplicated");
    let mut sink = MemorySink::new();
    copy.extract_all(&mut sink, &Control::new()).unwrap();
    assert_eq!(sink.files["b.txt"], b"two");
    // The list is of no use once the file changes.
    std::fs::write(&p, gzip(&tar(&[("c.txt", b"a different content")])[..])).unwrap();
    assert!(r.duplicate().is_none());
}

#[test]
fn opening_can_be_cancelled() {
    let dir = TempDir::new().unwrap();
    let p = dir.path().join("a.tar.gz");
    std::fs::write(&p, gzip(&tar(&[("a.txt", b"one")])[..])).unwrap();
    let ctl = Control::new();
    ctl.cancel();
    let r = kibotos_core::open_with(&p, &OpenOptions::default(), &ctl);
    assert!(matches!(r.err(), Some(Error::Cancelled)));
}

// ---------------------------------------------------------------- xz

/// The dictionary size comes from the file and is allocated up front.
#[test]
fn xz_with_a_huge_dictionary_is_refused() {
    let mut e = lzma_rust2::XzWriter::new(Vec::new(), lzma_rust2::XzOptions::with_preset(1)).unwrap();
    e.write_all(b"small").unwrap();
    let mut xz = e.finish().unwrap();
    // Block header after the 12-byte stream header: size, flags, then the
    // LZMA2 filter (id 0x21, 1 byte of properties: the dictionary size).
    let len = (usize::from(xz[12]) + 1) * 4;
    let at = 12 + xz[12..12 + len].windows(2).position(|w| w == [0x21, 1]).unwrap() + 2;
    xz[at] = 40; // 4 GiB - 1
    let mut crc = flate2::Crc::new();
    crc.update(&xz[12..12 + len - 4]);
    xz[12 + len - 4..12 + len].copy_from_slice(&crc.sum().to_le_bytes());

    let dir = TempDir::new().unwrap();
    let p = dir.path().join("a.xz");
    std::fs::write(&p, &xz).unwrap();
    assert!(read_all(&p).is_err());
    xz[at] = 18; // 2 MiB
    let mut crc = flate2::Crc::new();
    crc.update(&xz[12..12 + len - 4]);
    xz[12 + len - 4..12 + len].copy_from_slice(&crc.sum().to_le_bytes());
    std::fs::write(&p, &xz).unwrap();
    assert_eq!(read_all(&p).unwrap().files["a"], b"small");
}

// --------------------------------------------------------------- msi

/// A cabinet with one stored (not compressed) file.
fn cabinet(name: &str, data: &[u8]) -> Vec<u8> {
    let blocks: Vec<&[u8]> = data.chunks(0x8000).collect();
    let files_at = 36 + 8;
    let data_at = files_at + 16 + name.len() + 1;
    let total = data_at + data.len() + blocks.len() * 8;
    let mut c = Vec::with_capacity(total);
    let u32s = |c: &mut Vec<u8>, v: &[u32]| v.iter().for_each(|x| c.extend_from_slice(&x.to_le_bytes()));
    let u16s = |c: &mut Vec<u8>, v: &[u16]| v.iter().for_each(|x| c.extend_from_slice(&x.to_le_bytes()));
    c.extend_from_slice(b"MSCF");
    u32s(&mut c, &[0, total as u32, 0, files_at as u32, 0]);
    u16s(&mut c, &[0x0103, 1, 1, 0, 0, 0]);
    u32s(&mut c, &[data_at as u32]);
    u16s(&mut c, &[blocks.len() as u16, 0]);
    u32s(&mut c, &[data.len() as u32, 0]);
    u16s(&mut c, &[0, 0x58A1, 0, 0x20]);
    c.extend_from_slice(name.as_bytes());
    c.push(0);
    for b in blocks {
        u32s(&mut c, &[0]);
        u16s(&mut c, &[b.len() as u16, b.len() as u16]);
        c.extend_from_slice(b);
    }
    c
}

/// An MSI package with one file, `doc.txt` (key `f1`), in `cabinet`.
fn package(path: &Path, cabinet: &str, size: i32, with_sequence: bool) {
    use msi::{Column, Insert, Package, PackageType, Value};
    let key = |name: &str| Column::build(name).primary_key().string(72);
    let mut k = Package::create(PackageType::Installer, std::io::Cursor::new(Vec::new())).unwrap();
    k.create_table(
        "Directory",
        vec![key("Directory"), Column::build("Directory_Parent").nullable().string(72), Column::build("DefaultDir").string(255)],
    )
    .unwrap();
    k.insert_rows(Insert::into("Directory").row(vec![Value::from("TARGETDIR"), Value::Null, Value::from("SourceDir")])).unwrap();
    k.create_table("Component", vec![key("Component"), Column::build("Directory_").string(72)]).unwrap();
    k.insert_rows(Insert::into("Component").row(vec![Value::from("c"), Value::from("TARGETDIR")])).unwrap();
    k.create_table(
        "Media",
        vec![
            Column::build("DiskId").primary_key().int16(),
            Column::build("LastSequence").int16(),
            Column::build("Cabinet").nullable().string(255),
        ],
    )
    .unwrap();
    k.insert_rows(Insert::into("Media").row(vec![Value::Int(1), Value::Int(1), Value::from(cabinet)])).unwrap();
    let mut columns = vec![
        key("File"),
        Column::build("Component_").string(72),
        Column::build("FileName").string(255),
        Column::build("FileSize").int32(),
    ];
    let mut row = vec![Value::from("f1"), Value::from("c"), Value::from("doc.txt"), Value::Int(size)];
    if with_sequence {
        columns.push(Column::build("Sequence").int16());
        row.push(Value::Int(1));
    }
    k.create_table("File", columns).unwrap();
    k.insert_rows(Insert::into("File").row(row)).unwrap();
    k.flush().unwrap();
    std::fs::write(path, k.into_inner().unwrap().into_inner()).unwrap();
}

/// A package can name any path as its cabinet, even one on a server, which
/// would also send it the user's credentials.
#[test]
fn msi_cabinets_must_be_beside_the_package() {
    let dir = TempDir::new().unwrap();
    let here = dir.path().join("downloads");
    std::fs::create_dir_all(&here).unwrap();
    let secret = cabinet("f1", b"somebody else's file");
    std::fs::write(dir.path().join("x.cab"), &secret).unwrap();
    let p = here.join("setup.msi");
    let absolute = dir.path().join("x.cab").display().to_string();
    for name in ["../x.cab", "..\\x.cab", "\\\\localhost\\c$\\x.cab", absolute.as_str()] {
        package(&p, name, 20, true);
        let err = read_all(&p).err().unwrap_or_else(|| panic!("{name} was read"));
        assert!(matches!(&err, Error::Corrupt(m) if m.contains("unsafe cabinet path")), "{name}: {err:?}");
    }
    // The normal case.
    std::fs::write(here.join("x.cab"), &secret).unwrap();
    package(&p, "x.cab", 20, true);
    assert_eq!(read_all(&p).unwrap().files["doc.txt"], b"somebody else's file");
}

/// The tables are defined by the package itself, so any column can be
/// missing; the size of a file, wrong.
#[test]
fn msi_tables_are_not_trusted() {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("x.cab"), cabinet("f1", b"twenty bytes of data")).unwrap();
    let p = dir.path().join("setup.msi");
    package(&p, "x.cab", 20, false);
    assert_eq!(open(&p).unwrap().entries().len(), 1);
    package(&p, "x.cab", 7_000, true);
    assert_eq!(read_all(&p).unwrap().files["doc.txt"], b"twenty bytes of data");
}

/// The content is in the cabinet beside a tiny package: that is not a bomb.
#[test]
fn msi_ratio_counts_the_cabinets_beside_it() {
    let dir = TempDir::new().unwrap();
    let data = vec![5u8; 8 << 20];
    std::fs::write(dir.path().join("x.cab"), cabinet("f1", &data)).unwrap();
    let p = dir.path().join("setup.msi");
    package(&p, "x.cab", data.len() as i32, true);
    let ctl = Control::with_limits(Limits { max_ratio: 50, ratio_threshold: 1 << 20, ..Default::default() });
    let mut sink = MemorySink::new();
    open(&p).unwrap().extract_all(&mut sink, &ctl).unwrap();
    assert_eq!(sink.files["doc.txt"].len(), data.len());
}
