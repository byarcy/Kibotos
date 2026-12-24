//! End-to-end tests: build archives of every format, then list and extract
//! them through `kibotos_core::open`.

use std::collections::HashMap;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

use kibotos_core::{
    ArchiveIndex, ArchiveReader, Codec, Conflict, Control, DiskSink, EntryKind, Error, Format, LimitKind, Limits, MemorySink,
    OpenOptions, Overwrite, SkipReason, UnsafeReason,
};
use tempfile::TempDir;

/// Deterministic, poorly compressible bytes.
fn noise(len: usize) -> Vec<u8> {
    let mut x: u32 = 0x1234_5678;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as u8
        })
        .collect()
}

/// The sample tree used by every format.
fn sample() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("hello.txt", b"Hello, Kibotos!\n".to_vec()),
        ("docs/readme.md", b"# Readme\n".to_vec()),
        ("docs/sub/data.bin", noise(300_000)),
        ("empty.txt", Vec::new()),
        ("ñandú/日本.txt", "unicode ✓\n".as_bytes().to_vec()),
    ]
}

fn open(path: &Path) -> Box<dyn ArchiveReader> {
    kibotos_core::open(path, &OpenOptions::default()).unwrap()
}

fn open_pw(path: &Path, pw: &str) -> Box<dyn ArchiveReader> {
    kibotos_core::open(path, &OpenOptions { password: Some(pw.into()) }).unwrap()
}

fn extract_all(r: &mut dyn ArchiveReader) -> HashMap<String, Vec<u8>> {
    let mut sink = MemorySink::new();
    r.extract_all(&mut sink, &Control::new()).unwrap();
    sink.files
}

/// Lists, checks sizes and extracts everything, comparing with `sample()`.
fn check_roundtrip(path: &Path, format: Format) {
    let mut r = open(path);
    assert_eq!(r.format(), format, "{}", path.display());
    let files: Vec<_> = r.entries().iter().filter(|e| e.kind == EntryKind::File).collect();
    assert_eq!(files.len(), sample().len());
    for (name, data) in sample() {
        let e = r.entries().iter().find(|e| &*e.path == name).unwrap_or_else(|| panic!("missing {name}"));
        assert_eq!(e.size, Some(data.len() as u64), "{name}");
    }
    let out = extract_all(r.as_mut());
    for (name, data) in sample() {
        assert_eq!(out.get(name), Some(&data), "content of {name}");
    }
    let index = ArchiveIndex::build(r.entries());
    assert!(index.find("docs/sub/data.bin").is_some());
}

fn make_zip(path: &Path, password: Option<&str>) {
    let mut z = zip::ZipWriter::new(File::create(path).unwrap());
    let base = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let opts = match password {
        Some(pw) => base.with_aes_encryption(zip::AesMode::Aes256, pw),
        None => base,
    };
    z.add_directory("docs/", base).unwrap();
    for (name, data) in sample() {
        z.start_file(name, opts).unwrap();
        z.write_all(&data).unwrap();
    }
    z.finish().unwrap();
}

fn make_tar() -> Vec<u8> {
    let mut b = tar::Builder::new(Vec::new());
    for (name, data) in sample() {
        let mut h = tar::Header::new_gnu();
        h.set_size(data.len() as u64);
        h.set_mode(0o644);
        h.set_mtime(1_700_000_000);
        h.set_entry_type(tar::EntryType::Regular);
        b.append_data(&mut h, name, data.as_slice()).unwrap();
    }
    b.into_inner().unwrap()
}

fn compress(codec: Codec, data: &[u8]) -> Vec<u8> {
    match codec {
        Codec::Gzip => {
            let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
            e.write_all(data).unwrap();
            e.finish().unwrap()
        }
        Codec::Bzip2 => {
            let mut e = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::fast());
            e.write_all(data).unwrap();
            e.finish().unwrap()
        }
        Codec::Xz => {
            let mut e = lzma_rust2::XzWriter::new(Vec::new(), lzma_rust2::XzOptions::with_preset(1)).unwrap();
            e.write_all(data).unwrap();
            e.finish().unwrap()
        }
        Codec::Zstd => zstd::encode_all(data, 3).unwrap(),
        Codec::Lz4 => {
            let mut e = lz4_flex::frame::FrameEncoder::new(Vec::new());
            e.write_all(data).unwrap();
            e.finish().unwrap()
        }
        Codec::Lzma => {
            let opts = lzma_rust2::LzmaOptions::with_preset(1);
            let mut e = lzma_rust2::LzmaWriter::new_use_header(Vec::new(), &opts, Some(data.len() as u64)).unwrap();
            e.write_all(data).unwrap();
            e.finish().unwrap()
        }
        Codec::Lzip => {
            let mut e = lzma_rust2::LzipWriter::new(Vec::new(), lzma_rust2::LzipOptions::with_preset(1));
            e.write_all(data).unwrap();
            e.finish().unwrap()
        }
        Codec::Compress => panic!("no .Z encoder: use the sample.tar.Z fixture"),
    }
}

/// Codecs the tests can compress with.
const ENCODABLE: [Codec; 7] = [Codec::Gzip, Codec::Bzip2, Codec::Xz, Codec::Zstd, Codec::Lz4, Codec::Lzma, Codec::Lzip];

fn make_7z(path: &Path, password: Option<&str>, solid: bool) {
    use sevenz_rust2::{ArchiveEntry, ArchiveWriter, Password};
    let mut w = ArchiveWriter::create(path).unwrap();
    if let Some(pw) = password {
        w.set_content_methods(vec![
            sevenz_rust2::encoder_options::AesEncoderOptions::new(Password::from(pw)).into(),
            sevenz_rust2::EncoderMethod::LZMA2.into(),
        ]);
        w.set_encrypt_header(true);
    }
    w.push_archive_entry::<&[u8]>(ArchiveEntry::new_directory("docs"), None).unwrap();
    if solid {
        let entries: Vec<_> = sample().iter().map(|(n, _)| ArchiveEntry::new_file(n)).collect();
        let data = sample();
        let readers = data.iter().map(|(_, d)| d.as_slice().into()).collect();
        w.push_archive_entries(entries, readers).unwrap();
    } else {
        for (name, data) in sample() {
            w.push_archive_entry(ArchiveEntry::new_file(name), Some(data.as_slice())).unwrap();
        }
    }
    w.finish().unwrap();
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

// ---------------------------------------------------------------- formats

#[test]
fn zip_roundtrip() {
    let dir = TempDir::new().unwrap();
    let p = dir.path().join("a.cbz"); // extension does not matter
    make_zip(&p, None);
    check_roundtrip(&p, Format::Zip);
    let r = open(&p);
    let docs = r.entries().iter().find(|e| &*e.path == "docs").unwrap();
    assert!(docs.is_dir());
    assert!(r.entries().iter().all(|e| e.modified.is_some()));
}

#[test]
fn zip_password() {
    let dir = TempDir::new().unwrap();
    let p = dir.path().join("enc.zip");
    make_zip(&p, Some("secreto"));

    let mut r = open(&p);
    assert!(r.entries().iter().any(|e| e.encrypted));
    let err = r.extract_all(&mut MemorySink::new(), &Control::new()).unwrap_err();
    assert!(matches!(err, Error::PasswordRequired), "{err:?}");

    r.set_password(Some("wrong"));
    let err = r.extract_all(&mut MemorySink::new(), &Control::new()).unwrap_err();
    assert!(matches!(err, Error::WrongPassword), "{err:?}");

    r.set_password(Some("secreto"));
    let out = extract_all(r.as_mut());
    assert_eq!(out["hello.txt"], b"Hello, Kibotos!\n");
}

#[test]
fn sevenz_roundtrip_solid_and_not() {
    let dir = TempDir::new().unwrap();
    for solid in [true, false] {
        let p = dir.path().join(format!("a{solid}.7z"));
        make_7z(&p, None, solid);
        check_roundtrip(&p, Format::SevenZip);
    }
}

#[test]
fn sevenz_selective_extraction() {
    let dir = TempDir::new().unwrap();
    let p = dir.path().join("s.7z");
    make_7z(&p, None, true);
    let mut r = open(&p);
    let id = r.entries().iter().find(|e| &*e.path == "ñandú/日本.txt").unwrap().id;
    let mut sink = MemorySink::new();
    r.extract(&[id], &mut sink, &Control::new()).unwrap();
    assert_eq!(sink.files.len(), 1);
    assert_eq!(sink.files["ñandú/日本.txt"], "unicode ✓\n".as_bytes());
}

#[test]
fn sevenz_encrypted_header() {
    let dir = TempDir::new().unwrap();
    let p = dir.path().join("enc.7z");
    make_7z(&p, Some("clave"), true);
    let err = kibotos_core::open(&p, &OpenOptions::default()).err().unwrap();
    assert!(matches!(err, Error::PasswordRequired), "{err:?}");
    let err = kibotos_core::open(&p, &OpenOptions { password: Some("mala".into()) }).err().unwrap();
    assert!(matches!(err, Error::WrongPassword | Error::Corrupt(_)), "{err:?}");
    let mut r = open_pw(&p, "clave");
    assert_eq!(extract_all(r.as_mut())["hello.txt"], b"Hello, Kibotos!\n");
}

#[test]
fn tar_all_codecs() {
    let dir = TempDir::new().unwrap();
    let tar = make_tar();
    let p = dir.path().join("a.tar");
    std::fs::write(&p, &tar).unwrap();
    check_roundtrip(&p, Format::Tar(None));
    for codec in ENCODABLE {
        let p = dir.path().join(format!("a.tar.{}", codec.name()));
        std::fs::write(&p, compress(codec, &tar)).unwrap();
        check_roundtrip(&p, Format::Tar(Some(codec)));
    }
}

#[test]
fn unix_compress_fixture() {
    // Made by a compress.c-style encoder and checked with 7-Zip.
    let mut r = open(&fixture("sample.tar.Z"));
    assert_eq!(r.format(), Format::Tar(Some(Codec::Compress)));
    let out = extract_all(r.as_mut());
    assert_eq!(out["leeme.txt"], b"hola desde compress\n".repeat(40));
    assert_eq!(out["dir/datos.csv"], b"a,b,c\n".repeat(700));
    assert_eq!(out["dir/ñ.txt"], "ñandú\n".as_bytes());
}

#[test]
fn lzma_detection_needs_valid_data() {
    let dir = TempDir::new().unwrap();
    // Looks like an .lzma header but does not decode.
    let mut fake = vec![0x5D, 0, 0, 0x10, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF];
    fake.extend(std::iter::repeat_n(0xAB, 600));
    let p = dir.path().join("fake.lzma");
    std::fs::write(&p, &fake).unwrap();
    assert!(matches!(kibotos_core::detect_path(&p), Err(Error::UnknownFormat)));
}

#[test]
fn tgz_by_content_not_extension() {
    let dir = TempDir::new().unwrap();
    let p = dir.path().join("misnamed.zip");
    std::fs::write(&p, compress(Codec::Gzip, &make_tar())).unwrap();
    assert_eq!(kibotos_core::detect_path(&p).unwrap(), Format::Tar(Some(Codec::Gzip)));
}

#[test]
fn single_compressed_files() {
    let dir = TempDir::new().unwrap();
    let data = noise(100_000);
    for codec in ENCODABLE {
        let p = dir.path().join(format!("notes.txt.{}", codec.extensions_for_tests()));
        std::fs::write(&p, compress(codec, &data)).unwrap();
        let mut r = open(&p);
        assert_eq!(r.format(), Format::Compressed(codec));
        assert_eq!(r.entries().len(), 1);
        assert_eq!(&*r.entries()[0].path, "notes.txt");
        if matches!(codec, Codec::Xz | Codec::Zstd | Codec::Lzma | Codec::Lzip) {
            assert_eq!(r.entries()[0].size, Some(data.len() as u64), "{codec:?}");
        }
        assert_eq!(extract_all(r.as_mut())["notes.txt"], data);
    }
}

trait TestExt {
    fn extensions_for_tests(self) -> &'static str;
}
impl TestExt for Codec {
    fn extensions_for_tests(self) -> &'static str {
        match self {
            Codec::Gzip => "gz",
            Codec::Bzip2 => "bz2",
            Codec::Xz => "xz",
            Codec::Zstd => "zst",
            Codec::Lz4 => "lz4",
            Codec::Lzma => "lzma",
            Codec::Lzip => "lz",
            Codec::Compress => "Z",
        }
    }
}

#[test]
fn rar_fixtures() {
    let mut r = open(&fixture("version.rar"));
    assert_eq!(r.format(), Format::Rar);
    assert!(!r.format().can_write());
    assert_eq!(&*r.entries()[0].path, "VERSION");
    assert_eq!(extract_all(r.as_mut())["VERSION"], b"unrar-0.4.0");

    let mut r = open(&fixture("solid.rar"));
    assert_eq!(extract_all(r.as_mut())[".gitignore"], b"target\nCargo.lock\n");

    let r = open(&fixture("unicode.rar"));
    assert_eq!(&*r.entries()[0].path, "te…―st✌");
    // Dates come from the RAR5 FILETIME field (checks the packed FFI layout).
    let (y, ..) = r.entries()[0].modified.unwrap().civil();
    assert_eq!(y, 2019);
}

#[test]
fn rar_passwords() {
    let mut r = open(&fixture("crypted.rar"));
    assert!(r.entries()[0].encrypted);
    let err = r.extract_all(&mut MemorySink::new(), &Control::new()).unwrap_err();
    assert!(matches!(err, Error::PasswordRequired), "{err:?}");
    let mut r = open_pw(&fixture("crypted.rar"), "bad");
    let err = r.extract_all(&mut MemorySink::new(), &Control::new()).unwrap_err();
    assert!(matches!(err, Error::WrongPassword), "{err:?}");
    let mut r = open_pw(&fixture("crypted.rar"), "unrar");
    assert_eq!(extract_all(r.as_mut())[".gitignore"], b"target\nCargo.lock\n");

    // Encrypted headers: even listing needs the password.
    let err = kibotos_core::open(&fixture("comment-hpw-password.rar"), &OpenOptions::default()).err().unwrap();
    assert!(matches!(err, Error::PasswordRequired), "{err:?}");
    let r = open_pw(&fixture("comment-hpw-password.rar"), "password");
    assert_eq!(&*r.entries()[0].path, ".gitignore");
}

// ---------------------------------------------------------------- errors

#[test]
fn damaged_and_unknown_files() {
    let dir = TempDir::new().unwrap();
    let p = dir.path().join("junk.zip");
    std::fs::write(&p, b"this is not an archive at all").unwrap();
    assert!(matches!(kibotos_core::open(&p, &OpenOptions::default()), Err(Error::UnknownFormat)));

    // A ZIP cut in half loses its central directory.
    let full = dir.path().join("full.zip");
    make_zip(&full, None);
    let bytes = std::fs::read(&full).unwrap();
    let cut = dir.path().join("cut.zip");
    std::fs::write(&cut, &bytes[..bytes.len() / 2]).unwrap();
    let err = kibotos_core::open(&cut, &OpenOptions::default()).err().unwrap();
    assert!(matches!(err, Error::Corrupt(_)), "{err:?}");

    // A truncated tar.gz lists until the damage and reports it.
    let tgz = compress(Codec::Gzip, &make_tar());
    let p = dir.path().join("cut.tgz");
    std::fs::write(&p, &tgz[..tgz.len() / 2]).unwrap();
    let err = kibotos_core::open(&p, &OpenOptions::default()).err().unwrap();
    assert!(matches!(err, Error::Corrupt(_)), "{err:?}");
}

// ---------------------------------------------------------------- safety

fn evil_zip(path: &Path) {
    let mut z = zip::ZipWriter::new(File::create(path).unwrap());
    let o = zip::write::SimpleFileOptions::default();
    for name in ["../escape.txt", "/abs.txt", "C:/Windows/evil.txt", "dir/../../up.txt", "CON.txt", "ok/fine.txt"] {
        z.start_file(name, o).unwrap();
        z.write_all(b"x").unwrap();
    }
    z.add_symlink("link", "../../outside", o).unwrap();
    z.finish().unwrap();
}

#[test]
fn unsafe_paths_are_blocked() {
    let dir = TempDir::new().unwrap();
    let p = dir.path().join("evil.zip");
    evil_zip(&p);
    let dest = dir.path().join("out");
    let mut r = open(&p);
    let mut sink = DiskSink::new(&dest);
    r.extract_all(&mut sink, &Control::new()).unwrap();
    let report = sink.close().unwrap();

    assert_eq!(std::fs::read(dest.join("ok/fine.txt")).unwrap(), b"x");
    assert_eq!(report.files, 1);
    assert_eq!(report.blocked().count(), 6);
    let reasons: HashMap<_, _> = report.skipped.iter().map(|s| (s.path.as_str(), s.reason.clone())).collect();
    assert_eq!(reasons["../escape.txt"], SkipReason::Unsafe(UnsafeReason::Traversal));
    assert_eq!(reasons["/abs.txt"], SkipReason::Unsafe(UnsafeReason::Absolute));
    assert_eq!(reasons["C:/Windows/evil.txt"], SkipReason::Unsafe(UnsafeReason::Absolute));
    assert_eq!(reasons["dir/../../up.txt"], SkipReason::Unsafe(UnsafeReason::Traversal));
    assert_eq!(reasons["CON.txt"], SkipReason::Unsafe(UnsafeReason::ReservedName));
    assert_eq!(reasons["link"], SkipReason::Link);
    // Nothing was written next to the destination.
    let siblings: Vec<_> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(siblings.len(), 2, "{siblings:?}");
}

#[test]
fn disk_sink_writes_tree_and_respects_overwrite() {
    let dir = TempDir::new().unwrap();
    let p = dir.path().join("a.zip");
    make_zip(&p, None);
    let dest = dir.path().join("out");
    let mut r = open(&p);
    let mut sink = DiskSink::new(&dest);
    r.extract_all(&mut sink, &Control::new()).unwrap();
    sink.close().unwrap();
    for (name, data) in sample() {
        assert_eq!(std::fs::read(dest.join(name)).unwrap(), data, "{name}");
    }

    std::fs::write(dest.join("hello.txt"), b"mine").unwrap();
    let mut sink = DiskSink::new(&dest).overwrite(Overwrite::Never);
    r.extract_all(&mut sink, &Control::new()).unwrap();
    let report = sink.close().unwrap();
    assert_eq!(std::fs::read(dest.join("hello.txt")).unwrap(), b"mine");
    assert!(report.skipped.iter().any(|s| s.reason == SkipReason::Exists));
    assert_eq!(report.blocked().count(), 0);
}

#[test]
fn conflict_callback_decides() {
    let dir = TempDir::new().unwrap();
    let p = dir.path().join("a.zip");
    make_zip(&p, None);
    let dest = dir.path().join("out");
    let mut r = open(&p);
    let mut first = DiskSink::new(&dest);
    r.extract_all(&mut first, &Control::new()).unwrap();
    first.close().unwrap();
    for (name, _) in sample() {
        std::fs::write(dest.join(name), b"old").unwrap();
    }

    // Replace the first conflict, then skip all the others.
    let mut asked = 0;
    let answers = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = answers.clone();
    let sink = DiskSink::new(&dest).overwrite(Overwrite::Ask).on_conflict(Box::new(move |path, _| {
        seen.lock().unwrap().push(path.to_path_buf());
        asked += 1;
        if asked == 1 { Conflict::Replace } else { Conflict::SkipAll }
    }));
    let mut sink = sink;
    r.extract_all(&mut sink, &Control::new()).unwrap();
    let report = sink.close().unwrap();
    assert_eq!(answers.lock().unwrap().len(), 2, "asked once, then 'skip all'");
    assert_eq!(report.files, 1);
    let replaced = answers.lock().unwrap()[0].clone();
    assert_ne!(std::fs::read(&replaced).unwrap(), b"old");

    // Cancel stops the extraction.
    let mut sink = DiskSink::new(&dest).overwrite(Overwrite::Ask).on_conflict(Box::new(|_, _| Conflict::Cancel));
    let err = r.extract_all(&mut sink, &Control::new()).unwrap_err();
    assert!(matches!(err, Error::Cancelled));
}

#[test]
fn many_small_files_through_writer_pool() {
    let dir = TempDir::new().unwrap();
    let p = dir.path().join("many.zip");
    let mut z = zip::ZipWriter::new(File::create(&p).unwrap());
    let o = zip::write::SimpleFileOptions::default();
    for i in 0..500 {
        z.start_file(format!("d{}/f{i}.txt", i % 7), o).unwrap();
        z.write_all(format!("file {i}").as_bytes()).unwrap();
    }
    // The same path twice (written with different separators, which the
    // zip writer accepts): the later entry must win with parallel writes.
    for (name, v) in [("x/dup.txt", "first"), (r"x\dup.txt", "second")] {
        z.start_file(name, o).unwrap();
        z.write_all(v.as_bytes()).unwrap();
    }
    z.finish().unwrap();

    let mut r = open(&p);
    let dest = dir.path().join("out");
    let mut sink = DiskSink::new(&dest).writer_threads(4);
    r.extract_all(&mut sink, &Control::new()).unwrap();
    let report = sink.close().unwrap();
    assert_eq!(report.files, 502);
    for i in [0, 123, 499] {
        let got = std::fs::read_to_string(dest.join(format!("d{}/f{i}.txt", i % 7))).unwrap();
        assert_eq!(got, format!("file {i}"));
    }
    assert_eq!(std::fs::read_to_string(dest.join("x/dup.txt")).unwrap(), "second");
}

#[test]
fn extract_folder_relative_to_base() {
    let dir = TempDir::new().unwrap();
    let p = dir.path().join("a.zip");
    make_zip(&p, None);
    let mut r = open(&p);
    let index = ArchiveIndex::build(r.entries());
    let mut ids = Vec::new();
    index.entries_under(index.find("docs/sub").unwrap(), &mut ids);
    let dest = dir.path().join("out");
    let mut sink = DiskSink::new(&dest).base("docs");
    r.extract(&ids, &mut sink, &Control::new()).unwrap();
    sink.close().unwrap();
    assert!(dest.join("sub/data.bin").exists());
    assert!(!dest.join("docs").exists());
}

#[test]
fn multi_block_xz_decodes_in_parallel() {
    // Several 1 MiB blocks, like `xz -T` output: decoded on several threads.
    let dir = TempDir::new().unwrap();
    let mut data = noise(1 << 20);
    data.extend(b"texto repetido ".repeat(300_000));
    data.extend(noise(700_000));
    let mut opts = lzma_rust2::XzOptions::with_preset(1);
    opts.block_size = std::num::NonZeroU64::new(1 << 20);
    let mut w = lzma_rust2::XzWriterMt::new(Vec::new(), opts, 2).unwrap();
    w.write_all(&data).unwrap();
    let xz = w.finish().unwrap();
    let p = dir.path().join("datos.bin.xz");
    std::fs::write(&p, &xz).unwrap();

    let mut r = open(&p);
    let out = extract_all(r.as_mut());
    assert_eq!(out.len(), 1);
    assert!(out.values().next().unwrap() == &data);

    // A truncated file fails cleanly instead of hanging or panicking.
    std::fs::write(&p, &xz[..xz.len() - 100]).unwrap();
    if let Ok(mut r) = kibotos_core::open(&p, &OpenOptions::default()) {
        assert!(r.extract_all(&mut MemorySink::new(), &Control::new()).is_err());
    }
}

#[test]
fn extract_items_from_several_folders_by_name() {
    // Filter results from different folders, dragged out together.
    let dir = TempDir::new().unwrap();
    let p = dir.path().join("a.zip");
    make_zip(&p, None);
    let mut r = open(&p);
    let index = ArchiveIndex::build(r.entries());
    let mut ids = Vec::new();
    for path in ["docs/sub/data.bin", "docs/readme.md", "ñandú/日本.txt"] {
        index.entries_under(index.find(path).unwrap(), &mut ids);
    }
    let dest = dir.path().join("out");
    let mut sink = DiskSink::new(&dest).bases(["docs/sub", "docs", "ñandú"]);
    r.extract(&ids, &mut sink, &Control::new()).unwrap();
    sink.close().unwrap();
    for name in ["data.bin", "readme.md", "日本.txt"] {
        assert!(dest.join(name).is_file(), "{name}");
    }
    assert!(!dest.join("docs").exists());
}

// ---------------------------------------------------------------- limits

#[test]
fn ratio_limit_stops_bombs() {
    let dir = TempDir::new().unwrap();
    let p = dir.path().join("bomb.zip");
    let mut z = zip::ZipWriter::new(File::create(&p).unwrap());
    let o = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .large_file(false);
    z.start_file("zeros.bin", o).unwrap();
    let chunk = vec![0u8; 1 << 20];
    for _ in 0..20 {
        z.write_all(&chunk).unwrap();
    }
    z.finish().unwrap();

    let mut r = open(&p);
    let ctl = Control::with_limits(Limits { max_ratio: 100, ratio_threshold: 1 << 20, ..Limits::default() });
    let err = r.extract_all(&mut MemorySink::new(), &ctl).unwrap_err();
    assert!(matches!(err, Error::LimitExceeded(LimitKind::Ratio)), "{err:?}");

    let ctl = Control::with_limits(Limits { max_total_bytes: 1 << 20, ..Limits::default() });
    let err = r.extract_all(&mut MemorySink::new(), &ctl).unwrap_err();
    assert!(matches!(err, Error::LimitExceeded(LimitKind::TotalSize)), "{err:?}");

    // Default limits allow it: 20 MiB of zeros is a normal file.
    extract_all(r.as_mut());
}

#[test]
fn cancellation_removes_partial_file() {
    let dir = TempDir::new().unwrap();
    let p = dir.path().join("a.zip");
    make_zip(&p, None);
    let mut r = open(&p);
    let ctl = Control::new();
    ctl.cancel();
    let dest = dir.path().join("out");
    let err = r.extract_all(&mut DiskSink::new(&dest), &ctl).unwrap_err();
    assert!(matches!(err, Error::Cancelled));
    assert!(!dest.join("hello.txt").exists());
}

#[test]
fn progress_is_reported() {
    let dir = TempDir::new().unwrap();
    let p = dir.path().join("a.7z");
    make_7z(&p, None, true);
    let mut r = open(&p);
    let ctl = Control::new();
    r.extract_all(&mut MemorySink::new(), &ctl).unwrap();
    let pr = ctl.progress();
    let total: u64 = sample().iter().map(|(_, d)| d.len() as u64).sum();
    assert_eq!(pr.bytes_done, total);
    assert_eq!(pr.bytes_total, total);
    assert_eq!(pr.entries_done, pr.entries_total);
}

#[cfg(windows)]
#[test]
fn mark_of_the_web_reaches_every_file() {
    use kibotos_core::zone::{self, Zone};
    let dir = TempDir::new().unwrap();
    let p = dir.path().join("descargado.zip");
    let mut z = zip::ZipWriter::new(File::create(&p).unwrap());
    let when = zip::DateTime::from_date_and_time(2020, 5, 17, 10, 20, 30).unwrap();
    let o = zip::write::SimpleFileOptions::default().last_modified_time(when);
    // Small files go through the writer threads and large ones are streamed.
    // None is left out for its type: a Python module or a script library
    // next to a program is as dangerous as the program.
    let names = [("setup.exe", 10), ("grande.docm", 400_000), ("leeme.txt", 10), ("modulo.py", 10), ("sin-extension", 400_000)];
    for (name, len) in names {
        z.start_file(name, o).unwrap();
        z.write_all(&noise(len)).unwrap();
    }
    z.finish().unwrap();
    let mut ads = p.as_os_str().to_owned();
    ads.push(":Zone.Identifier");
    std::fs::write(&ads, b"[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();

    let mark = zone::read(&p).expect("archive has a mark");
    let dest = dir.path().join("out");
    let mut sink = DiskSink::new(&dest).zone(Some(Zone { data: mark.clone() }));
    open(&p).extract_all(&mut sink, &Control::new()).unwrap();
    sink.close().unwrap();
    let plain = dir.path().join("unmarked");
    let mut sink = DiskSink::new(&plain);
    open(&p).extract_all(&mut sink, &Control::new()).unwrap();
    sink.close().unwrap();
    let date = |p: PathBuf| std::fs::metadata(p).unwrap().modified().unwrap();
    for (name, len) in names {
        let file = dest.join(name);
        assert_eq!(zone::read(&file).as_ref(), Some(&mark), "{name}");
        assert_eq!(std::fs::read(&file).unwrap(), noise(len), "{name}");
        // Writing the mark must not change the date of the file.
        assert_eq!(date(file), date(plain.join(name)), "{name}");
    }
}

/// Splits `data` into `name.001`, `name.002`, ... of `size` bytes.
fn split_into(dir: &Path, name: &str, data: &[u8], size: usize) {
    for (i, chunk) in data.chunks(size).enumerate() {
        std::fs::write(dir.join(format!("{name}.{:03}", i + 1)), chunk).unwrap();
    }
}

#[test]
fn split_archives_open_from_any_part() {
    let dir = TempDir::new().unwrap();
    let z = dir.path().join("whole.7z");
    make_7z(&z, None, true);
    split_into(dir.path(), "a.7z", &std::fs::read(&z).unwrap(), 50_000);
    let zip = dir.path().join("whole.zip");
    make_zip(&zip, None);
    split_into(dir.path(), "b.zip", &std::fs::read(&zip).unwrap(), 40_000);
    let tgz = compress(Codec::Gzip, &make_tar());
    split_into(dir.path(), "c.tar.gz", &tgz, 30_000);

    check_roundtrip(&dir.path().join("a.7z.002"), Format::SevenZip);
    check_roundtrip(&dir.path().join("b.zip.001"), Format::Zip);
    check_roundtrip(&dir.path().join("c.tar.gz.003"), Format::Tar(Some(Codec::Gzip)));
    assert_eq!(kibotos_core::first_part(&dir.path().join("a.7z.003")), dir.path().join("a.7z.001"));

    // A missing part is named, not reported as damage.
    std::fs::remove_file(dir.path().join("a.7z.004")).unwrap();
    match kibotos_core::open(&dir.path().join("a.7z.001"), &OpenOptions::default()) {
        Err(Error::MissingVolume(name)) => assert_eq!(name, "a.7z.004"),
        Err(e) => panic!("unexpected error {e}"),
        Ok(_) => panic!("opened a split with a missing part"),
    }
}

#[test]
fn spanned_zip_offsets_are_rebased() {
    // span.z01, span.z02, span.zip: a WinZip-style spanned set whose
    // offsets count from each part.
    for part in ["span.z01", "span.z02", "span.zip"] {
        let mut r = open(&fixture(part));
        assert_eq!(r.format(), Format::Zip);
        let out = extract_all(r.as_mut());
        assert_eq!(out["docs/readme.txt"], "hola mundo\n".repeat(50).into_bytes());
        assert_eq!(out["data/más.txt"], "ñandú ".repeat(300).into_bytes());
        assert_eq!(out["data/noise.bin"].len(), 9000);
    }
}

/// Checks the tree written by the fixture generator (CAB and ISO fixtures).
fn check_fixture_tree(out: &HashMap<String, Vec<u8>>) {
    assert_eq!(out["leeme.txt"], b"hola ISO\n");
    assert_eq!(out["carpeta/sub/año ñandú.txt"], "unicode ✓\n".repeat(100).into_bytes());
    assert_eq!(out["carpeta/datos.bin"].len(), 6000);
    let text = String::from_utf8(out["texto.txt"].clone()).unwrap();
    assert_eq!(text.split(' ').count(), 20000);
    assert!(text.ends_with("17"), "last word of texto.txt (19999 % 97)");
}

#[test]
fn cabinets_mszip_and_lzx() {
    // Made with Windows' makecab; texto.txt spans several 32 KiB blocks,
    // so MSZIP's history between blocks is exercised.
    for name in ["cab-mszip.cab", "cab-lzx.cab"] {
        let mut r = open(&fixture(name));
        assert_eq!(r.format(), Format::Cab);
        assert_eq!(r.entries().len(), 4);
        check_fixture_tree(&extract_all(r.as_mut()));
        // One file alone, from the middle of the folder.
        let id = r.entries().iter().find(|e| &*e.path == "carpeta/datos.bin").unwrap().id;
        let mut sink = MemorySink::new();
        r.extract(&[id], &mut sink, &Control::new()).unwrap();
        assert_eq!(sink.files.len(), 1);
        assert_eq!(sink.files["carpeta/datos.bin"].len(), 6000);
    }
}

#[test]
fn disc_images_joliet_and_udf() {
    // Made with Windows' IMAPI2 (ISO 9660 + Joliet, and UDF alone), stored
    // as .xz to keep the repository small.
    let dir = TempDir::new().unwrap();
    for name in ["disc-joliet.iso", "disc-udf.iso"] {
        let xz = std::fs::read(fixture(&format!("{name}.xz"))).unwrap();
        let mut iso = Vec::new();
        std::io::Read::read_to_end(&mut lzma_rust2::XzReader::new(xz.as_slice(), true), &mut iso).unwrap();
        let p = dir.path().join(name);
        std::fs::write(&p, &iso).unwrap();
        let mut r = open(&p);
        assert_eq!(r.format(), Format::Iso, "{name}");
        assert!(r.entries().iter().any(|e| &*e.path == "vacía" && e.kind == EntryKind::Dir), "{name}: empty folder");
        check_fixture_tree(&extract_all(r.as_mut()));
    }
}

#[test]
fn disc_image_loops_are_rejected() {
    // A Joliet image whose root directory record points at itself from
    // inside: the walk must stop instead of recursing forever.
    let dir = TempDir::new().unwrap();
    let xz = std::fs::read(fixture("disc-joliet.iso.xz")).unwrap();
    let mut iso = Vec::new();
    std::io::Read::read_to_end(&mut lzma_rust2::XzReader::new(xz.as_slice(), true), &mut iso).unwrap();
    // Point every subdirectory record at the root's extent.
    let svd = (16..32).map(|i| i * 2048).find(|&o| iso[o] == 2 && &iso[o + 1..o + 6] == b"CD001").unwrap();
    let root_lba = u32::from_le_bytes(iso[svd + 158..svd + 162].try_into().unwrap());
    let root = root_lba as usize * 2048;
    let mut p = root;
    while iso[p] != 0 {
        let len = iso[p] as usize;
        if iso[p + 25] & 2 != 0 && iso[p + 32] > 1 {
            iso[p + 2..p + 6].copy_from_slice(&root_lba.to_le_bytes());
        }
        p += len;
    }
    let p = dir.path().join("loop.iso");
    std::fs::write(&p, &iso).unwrap();
    match kibotos_core::open(&p, &OpenOptions::default()) {
        Err(Error::Corrupt(_)) => {}
        Err(e) => panic!("unexpected error {e}"),
        Ok(_) => panic!("opened an image with a directory loop"),
    }
}
