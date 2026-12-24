//! Changing an existing archive: removing, renaming and replacing entries,
//! adding files and folders from disk, and creating empty folders.
//!
//! The archive is never modified in place. A new archive is written next to
//! it (`name.kibotos-part`), checked, and only then renamed over the
//! original, so a failure or a cancellation leaves the original untouched.
//!
//! - ZIP: entries that are kept are copied as they are (still compressed,
//!   still encrypted), so changing a large ZIP costs little more than
//!   copying it.
//! - tar (plain, gz, bz2, xz, zst): rewritten in one pass from the old
//!   stream to the new one; headers of kept entries (links, modes, owners)
//!   are copied.
//! - 7z: kept entries are extracted to a temporary folder and everything is
//!   compressed again. Solid blocks cannot be cut, so this is what changing
//!   a 7z costs. The folder is next to the archive (the same disk as the
//!   result), except for an encrypted archive: its plain content goes to
//!   the user's own temporary folder instead of a possibly shared one.
//!
//! RAR is never written (the unRAR license forbids building a RAR
//! compressor); ISO, CAB, MSI, single compressed files and split archives
//! are read-only.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use crate::create::{self, CreateFormat, CreateOptions, CreateReport, Item, Level, SkipCause};
use crate::entry::normalize_path;
use crate::zone::Zone;
use crate::{Codec, Control, Entry, EntryId, EntryKind, Error, ExtractSink, Format, Result, Timestamp};

/// What to change. Paths inside the archive use `/` and no trailing `/`.
#[derive(Clone, Debug, Default)]
pub struct Changes {
    /// Entries to remove (a folder's content must be listed too).
    pub remove: Vec<EntryId>,
    /// Entries that move or get a new name: id and new path.
    pub rename: Vec<(EntryId, String)>,
    /// Entries whose content is replaced by a file on disk (an edited copy).
    pub replace: Vec<(EntryId, PathBuf)>,
    /// Files and folders on disk to add inside `add_into`. An entry with
    /// the same path as an added item is replaced by it.
    pub add: Vec<PathBuf>,
    /// Folder of the archive the added items go into ("" for the root).
    pub add_into: String,
    /// Empty folders to create (full paths inside the archive).
    pub new_dirs: Vec<String>,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.remove.is_empty() && self.rename.is_empty() && self.replace.is_empty() && self.add.is_empty() && self.new_dirs.is_empty()
    }
}

#[derive(Clone, Debug, Default)]
pub struct UpdateOptions {
    /// Password of the archive. Needed for 7z archives with encrypted
    /// content (they are compressed again) and to encrypt added files.
    pub password: Option<String>,
    /// ZIP: encrypt added and replaced files with `password` (AES-256).
    /// 7z: the whole new archive is encrypted when `password` is set.
    pub encrypt_new: bool,
    /// Compression level for new content (and for the whole 7z or tar).
    pub level: Level,
    /// Worker threads; 0 means one per logical processor.
    pub threads: usize,
    /// Encrypted 7z: folder where the decrypted content is kept while it is
    /// compressed again. `None` uses the system's temporary folder.
    pub staging: Option<PathBuf>,
}

/// What a finished update did.
#[derive(Clone, Debug, Default)]
pub struct UpdateReport {
    pub removed: u64,
    pub renamed: u64,
    pub replaced: u64,
    /// Files and folders added (folders count with their content).
    pub added: u64,
    /// Size of the new archive.
    pub bytes_out: u64,
    /// Inputs that could not be added.
    pub skipped: Vec<(PathBuf, SkipCause)>,
}

/// Whether Kibotos can change archives of this format.
pub fn can_update(format: Format) -> bool {
    match format {
        Format::Zip | Format::SevenZip => true,
        Format::Tar(None) => true,
        Format::Tar(Some(c)) => CreateFormat::tar_codec_supported(c),
        _ => false,
    }
}

/// One item of the new archive, in order.
enum Out {
    /// An entry of the old archive, under its (possibly new) path.
    Keep(EntryId, String),
    /// An entry of the old archive whose content now comes from a file.
    Replace(EntryId, String, PathBuf),
    /// A file or folder from disk (or a new empty folder). `replaces`: it
    /// takes the place of a file of the old archive, so it cannot be left
    /// out if it turns out to be unreadable.
    Add { item: Item, replaces: bool },
}

/// Checks a path given for the archive: normalized, relative, no `..`.
fn clean_name(raw: &str) -> Result<String> {
    let name = normalize_path(raw);
    let bad = name.is_empty()
        || name.starts_with('/')
        || name.split('/').any(|c| c == "." || c == ".." || c.contains(':'))
        || crate::safety::safe_join(Path::new("x"), &name).is_err();
    if bad {
        return Err(Error::Unsupported(format!("invalid name in archive: {raw}")));
    }
    Ok(name)
}

fn modified_secs(t: Option<Timestamp>) -> Option<i64> {
    match t? {
        Timestamp::Utc(s) => Some(s),
        Timestamp::Local(s) => Some(crate::time::local_to_utc(s)),
    }
}

/// Works out the new archive's content from the old entries and the changes.
/// `exclude`: files never added (the archive itself and its temporary file).
fn plan(
    entries: &[Entry],
    changes: &Changes,
    exclude: &[PathBuf],
    ctl: &Control,
    skipped: &mut Vec<(PathBuf, SkipCause)>,
) -> Result<(Vec<Out>, UpdateReport)> {
    let mut report = UpdateReport::default();
    let removed: HashSet<EntryId> = changes.remove.iter().copied().collect();
    let mut renamed: HashMap<EntryId, String> = HashMap::new();
    for (id, name) in &changes.rename {
        renamed.insert(*id, clean_name(name)?);
    }
    let replaced: HashMap<EntryId, &PathBuf> = changes.replace.iter().map(|(id, p)| (*id, p)).collect();

    // Items from disk, named inside `add_into`.
    let into = if changes.add_into.is_empty() { String::new() } else { clean_name(&changes.add_into)? };
    let mut added = create::collect(&changes.add, exclude, ctl, skipped)?;
    for item in &mut added {
        item.name = if into.is_empty() { item.name.clone() } else { format!("{into}/{}", item.name) };
    }
    for d in &changes.new_dirs {
        let name = clean_name(d)?;
        let now = create::unix_secs(Ok(std::time::SystemTime::now()));
        added.push(Item { name, path: PathBuf::new(), dir: true, size: 0, modified: now, attributes: 0x10 });
    }
    // Added items replace entries with the same path (Windows compares
    // names without case, so the old one would clash on extraction).
    let shadow: HashSet<String> = added.iter().map(|i| i.name.to_lowercase()).collect();
    let mut shadowed: HashSet<String> = HashSet::new();

    let mut out = Vec::with_capacity(entries.len() + added.len());
    for e in entries {
        if removed.contains(&e.id) {
            report.removed += 1;
            continue;
        }
        let name = match renamed.get(&e.id) {
            Some(n) => {
                report.renamed += 1;
                n.clone()
            }
            None => e.path.to_string(),
        };
        let key = name.to_lowercase();
        if shadow.contains(&key) {
            // Replaced by the added item. An added folder takes the place
            // of the old folder entry; what was inside it is kept.
            if e.kind != EntryKind::Dir {
                shadowed.insert(key);
            }
            continue;
        }
        match replaced.get(&e.id) {
            Some(p) if e.kind == EntryKind::File => {
                report.replaced += 1;
                out.push(Out::Replace(e.id, name, (*p).clone()));
            }
            _ => out.push(Out::Keep(e.id, name)),
        }
    }
    report.added = added.len() as u64;
    out.extend(added.into_iter().map(|item| Out::Add { replaces: shadowed.contains(&item.name.to_lowercase()), item }));
    Ok((out, report))
}

/// What every format's writer works with.
struct UpdateCtx<'a> {
    archive: &'a Path,
    entries: &'a [Entry],
    out: &'a [Out],
    opts: &'a UpdateOptions,
    temp: &'a Path,
    ctl: &'a Control,
}

/// Applies `changes` to `archive`. The original is replaced only when the
/// new archive is complete and opens correctly.
pub fn update(archive: &Path, changes: &Changes, opts: &UpdateOptions, ctl: &Control) -> Result<UpdateReport> {
    let format = crate::detect_path(archive)?;
    if !can_update(format) {
        return Err(Error::Unsupported(format!("changing {} archives", format.name())));
    }
    if crate::volume::Source::open(archive)?.is_split() {
        return Err(Error::Unsupported("changing split archives".into()));
    }
    let reader = crate::open_as(archive, format, &crate::OpenOptions { password: opts.password.clone() }, ctl)?;
    let entries = reader.entries().to_vec();
    drop(reader);
    let mut skipped = Vec::new();
    let temp = create::temp_path(archive);
    let (out, mut report) = plan(&entries, changes, &[archive.to_owned(), temp.clone()], ctl, &mut skipped)?;

    let cx = UpdateCtx { archive, entries: &entries, out: &out, opts, temp: &temp, ctl };
    let result = match format {
        Format::Zip => write_zip(&cx, &mut skipped),
        Format::SevenZip => write_7z(&cx, &mut skipped),
        Format::Tar(codec) => write_tar(&cx, codec, &mut skipped),
        _ => unreachable!(),
    }
    .and_then(|()| verify(&cx, format, &skipped))
    .and_then(|()| {
        // The mark of a downloaded archive is a stream of the old file: the
        // new one would lose it, and so would what is extracted from it.
        match crate::zone::read(archive) {
            Some(data) => Ok(Zone { data }.apply(&temp)?),
            None => Ok(()),
        }
    })
    .and_then(|()| ctl.check());
    if let Err(e) = result {
        let _ = std::fs::remove_file(&temp);
        return Err(if ctl.is_cancelled() { Error::Cancelled } else { e });
    }
    replace_file(&temp, archive).inspect_err(|_| {
        let _ = std::fs::remove_file(&temp);
    })?;
    report.bytes_out = std::fs::metadata(archive).map(|m| m.len()).unwrap_or(0);
    report.skipped = skipped;
    Ok(report)
}

/// Lists the new archive and checks that everything planned is there, one
/// entry for each, before it replaces the original: kept files must have the
/// size and CRC they had. Only an added file that could not be read may be
/// missing, and only if it was not taking the place of another one.
///
/// A compressed tar has to be decompressed again for this; it is still a
/// fraction of the time it took to compress.
fn verify(cx: &UpdateCtx, format: Format, skipped: &[(PathBuf, SkipCause)]) -> Result<()> {
    let reader = crate::open_as(cx.temp, format, &crate::OpenOptions { password: cx.opts.password.clone() }, cx.ctl)?;
    let mut have: HashMap<String, Vec<&Entry>> = HashMap::new();
    for e in reader.entries() {
        have.entry(e.path.to_lowercase()).or_default().push(e);
    }
    let mut take = |name: &str, fits: &dyn Fn(&Entry) -> bool| -> Result<()> {
        let found = have.get_mut(&name.to_lowercase()).and_then(|list| {
            let i = list.iter().position(|e| fits(e))?;
            Some(list.swap_remove(i))
        });
        found.map(|_| ()).ok_or_else(|| Error::Corrupt(format!("the new archive is missing {name}")))
    };
    fn same<T: PartialEq>(a: Option<T>, b: Option<T>) -> bool {
        a.is_none() || b.is_none() || a == b
    }
    // The entries with something to compare choose first: names that differ
    // only in case share a list.
    for o in cx.out {
        if let Out::Keep(id, name) = o {
            let old = &cx.entries[*id as usize];
            if old.kind == EntryKind::File {
                take(name, &|new| new.kind == EntryKind::File && same(old.size, new.size) && same(old.crc, new.crc))?;
            }
        }
    }
    let skipped: HashMap<&Path, &SkipCause> = skipped.iter().map(|(p, c)| (p.as_path(), c)).collect();
    for o in cx.out {
        match o {
            Out::Keep(id, _) if cx.entries[*id as usize].kind == EntryKind::File => {}
            Out::Keep(id, name) => take(name, &|new| new.kind == cx.entries[*id as usize].kind)?,
            Out::Replace(_, name, _) => take(name, &|new| new.kind == EntryKind::File)?,
            Out::Add { item, replaces } => match skipped.get(item.path.as_path()) {
                Some(cause) if *replaces => return Err(unreadable(&item.name, cause)),
                Some(_) => {}
                None => take(&item.name, &|new| new.is_dir() == item.dir)?,
            },
        }
    }
    Ok(())
}

/// A file the new archive cannot do without could not be read.
fn unreadable(name: &str, cause: &SkipCause) -> Error {
    let why = match cause {
        SkipCause::Unreadable(e) => e.as_str(),
        SkipCause::Link => "it is a link",
    };
    Error::Io(io::Error::other(format!("{name}: {why}")))
}

/// Renames `temp` over `target`. Retries for a moment: an antivirus or the
/// shell's preview may hold the archive briefly.
fn replace_file(temp: &Path, target: &Path) -> Result<()> {
    let mut last = None;
    for attempt in 0..10 {
        match std::fs::rename(temp, target) {
            Ok(()) => return Ok(()),
            Err(e) => last = Some(e),
        }
        std::thread::sleep(std::time::Duration::from_millis(100 * (attempt + 1)));
    }
    Err(Error::Io(last.unwrap_or_else(|| io::Error::other("rename failed"))))
}

// ------------------------------------------------------------------- ZIP

fn zip_err(e: zip::result::ZipError, ctl: &Control) -> Error {
    if ctl.is_cancelled() { Error::Cancelled } else { crate::formats::zip::map_err(e) }
}

fn write_zip(cx: &UpdateCtx, skipped: &mut Vec<(PathBuf, SkipCause)>) -> Result<()> {
    let UpdateCtx { archive, entries, out, opts, temp, ctl } = *cx;
    let mut src = zip::ZipArchive::new(BufReader::with_capacity(1 << 20, File::open(archive)?)).map_err(|e| zip_err(e, ctl))?;
    if src.offset() > 0 {
        // Data before the archive (a self-extracting .exe stub) would be lost.
        return Err(Error::Unsupported("changing self-extracting archives".into()));
    }
    let total: u64 = out
        .iter()
        .map(|o| match o {
            Out::Keep(id, _) => entries[*id as usize].packed.unwrap_or(0),
            Out::Replace(_, _, p) => std::fs::metadata(p).map(|m| m.len()).unwrap_or(0),
            Out::Add { item, .. } => item.size,
        })
        .sum();
    ctl.set_totals(total, out.len() as u64);

    let mut w = zip::ZipWriter::new(BufWriter::with_capacity(1 << 20, File::create(temp)?));
    w.set_raw_comment(src.comment().to_vec().into_boxed_slice()).map_err(|e| zip_err(e, ctl))?;
    let password = opts.password.as_deref().filter(|p| opts.encrypt_new && !p.is_empty()).map(crate::codepage::zip_password_for_writing);
    let file_options = |modified: Option<i64>, size: u64| create::zip::entry_options(opts.level, password.as_deref(), modified, size);
    let add_file = |w: &mut zip::ZipWriter<BufWriter<File>>, name: &str, file: File, modified: Option<i64>| -> Result<()> {
        let size = file.metadata().map(|m| m.len()).unwrap_or(0);
        w.start_file(name, file_options(modified, size)).map_err(|e| zip_err(e, ctl))?;
        io::copy(&mut create::Counted { inner: BufReader::with_capacity(1 << 20, file), ctl }, w)
            .map_err(|e| create::io_err(e, ctl))?;
        Ok(())
    };

    for o in out {
        ctl.check()?;
        match o {
            Out::Keep(id, name) => {
                let e = &entries[*id as usize];
                let f = src.by_index_raw(*id as usize).map_err(|e| zip_err(e, ctl))?;
                if **name == *e.path {
                    // Not renamed: the name stays as stored, byte by byte.
                    w.raw_copy_file(f).map_err(|e| zip_err(e, ctl))?;
                } else {
                    let new_name = if e.is_dir() { format!("{name}/") } else { name.clone() };
                    w.raw_copy_file_rename(f, new_name).map_err(|e| zip_err(e, ctl))?;
                }
                ctl.add_bytes(e.packed.unwrap_or(0));
            }
            Out::Replace(_, name, path) => {
                add_file(&mut w, name, File::open(path)?, create::unix_secs(std::fs::metadata(path)?.modified()))?;
            }
            Out::Add { item, .. } if item.dir => {
                w.add_directory(format!("{}/", item.name), file_options(item.modified, 0)).map_err(|e| zip_err(e, ctl))?;
            }
            Out::Add { item, .. } => match File::open(&item.path) {
                Ok(f) => add_file(&mut w, &item.name, f, item.modified)?,
                // A file that vanished or is locked is left out and reported.
                Err(e) => {
                    skipped.push((item.path.clone(), SkipCause::Unreadable(e.to_string())));
                    continue;
                }
            },
        }
        ctl.add_entry();
    }
    w.finish().map_err(|e| zip_err(e, ctl))?.flush()?;
    Ok(())
}

// ------------------------------------------------------------------- 7z

/// Receives the kept files in the staging folder. Each is named after its
/// entry id, not its path: an archive may hold names that differ only in
/// case, or that Windows cannot store at all.
struct Staging<'a> {
    root: &'a Path,
    kept: &'a HashSet<EntryId>,
}

fn staged(root: &Path, id: EntryId) -> PathBuf {
    root.join(id.to_string())
}

impl ExtractSink for Staging<'_> {
    fn begin(&mut self, entry: &Entry) -> Result<Option<Box<dyn Write + '_>>> {
        if entry.is_dir() || !self.kept.contains(&entry.id) {
            return Ok(None);
        }
        let file = File::create(staged(self.root, entry.id))?;
        Ok(Some(Box::new(BufWriter::with_capacity(1 << 20, file))))
    }

    fn finish(&mut self, _entry: &Entry) -> Result<()> {
        Ok(())
    }
}

/// The staging folder, removed when the update ends, however it ends.
struct StagingDir(PathBuf);

impl StagingDir {
    /// Next to the archive (the same disk as the result, not the system
    /// drive), unless `private`: decrypted content must not be left, even
    /// for a moment, in a folder other people may be able to read.
    fn create(cx: &UpdateCtx, private: bool) -> Result<StagingDir> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let root = if private {
            let base = cx.opts.staging.clone().unwrap_or_else(std::env::temp_dir);
            base.join(format!("kibotos-edit-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)))
        } else {
            let name = cx.archive.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            cx.archive.with_file_name(format!(".{name}.kibotos-edit"))
        };
        // Left by an update that was killed.
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root)?;
        Ok(StagingDir(root))
    }
}

impl Drop for StagingDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The new 7z's items: kept entries from the staging folder, the rest from
/// disk.
fn sevenz_items(cx: &UpdateCtx, root: &Path) -> Result<Vec<Item>> {
    let mut items = Vec::with_capacity(cx.out.len());
    for o in cx.out {
        items.push(match o {
            Out::Keep(id, name) => {
                let e = &cx.entries[*id as usize];
                let (name, modified) = (name.clone(), modified_secs(e.modified));
                if e.is_dir() {
                    Item { name, path: PathBuf::new(), dir: true, size: 0, modified, attributes: 0x10 }
                } else {
                    // A staged file that is gone (an antivirus) is an error:
                    // the entry must not come out empty.
                    let path = staged(root, *id);
                    let size = std::fs::metadata(&path)?.len();
                    Item { name, path, dir: false, size, modified, attributes: 0 }
                }
            }
            Out::Replace(_, name, path) => {
                let meta = std::fs::metadata(path)?;
                let modified = create::unix_secs(meta.modified());
                Item { name: name.clone(), path: path.clone(), dir: false, size: meta.len(), modified, attributes: 0 }
            }
            Out::Add { item, .. } => item.clone(),
        });
    }
    Ok(items)
}

fn write_7z(cx: &UpdateCtx, skipped: &mut Vec<(PathBuf, SkipCause)>) -> Result<()> {
    let UpdateCtx { archive, entries, out, opts, temp, ctl } = *cx;
    if out.iter().any(|o| matches!(o, Out::Keep(id, _) if entries[*id as usize].kind == EntryKind::Link)) {
        return Err(Error::Unsupported("changing 7z archives that contain links".into()));
    }
    // Encrypted names stay encrypted: the header could not be read without
    // the password.
    let names_encrypted = matches!(crate::formats::sevenz::SevenZipBackend::open(archive, None), Err(Error::PasswordRequired));
    let password = opts.password.clone().filter(|p| !p.is_empty());
    let encrypted = entries.iter().any(|e| e.encrypted);
    if encrypted && password.is_none() {
        return Err(Error::PasswordRequired);
    }

    let staging = StagingDir::create(cx, encrypted || names_encrypted)?;
    let kept: HashSet<EntryId> = out
        .iter()
        .filter_map(|o| match o {
            Out::Keep(id, _) if !entries[*id as usize].is_dir() => Some(*id),
            _ => None,
        })
        .collect();
    if !kept.is_empty() {
        let mut reader = crate::formats::sevenz::SevenZipBackend::open(archive, password.as_deref())?;
        let ids: Vec<EntryId> = kept.iter().copied().collect();
        crate::ArchiveReader::extract(&mut reader, &ids, &mut Staging { root: &staging.0, kept: &kept }, ctl)?;
    }

    let items = sevenz_items(cx, &staging.0)?;
    ctl.restart();
    ctl.set_totals(items.iter().map(|i| i.size).sum(), items.iter().filter(|i| !i.dir).count() as u64);
    let copts = CreateOptions {
        format: CreateFormat::SevenZip,
        level: opts.level,
        password: if encrypted || opts.encrypt_new { password } else { None },
        encrypt_names: names_encrypted,
        threads: opts.threads,
    };
    let mut report = CreateReport::default();
    create::sevenz::write(temp, &items, &copts, ctl, &mut report)?;
    // Only files from disk may be left out, never what the archive had.
    if let Some((path, cause)) = report.skipped.iter().find(|(p, _)| p.starts_with(&staging.0)) {
        let name = items.iter().find(|i| i.path == *path).map_or("", |i| i.name.as_str());
        return Err(unreadable(name, cause));
    }
    skipped.extend(report.skipped);
    Ok(())
}

// ------------------------------------------------------------------- tar

/// Copies one tar record. With `rename` it gets that path; without, it stays
/// exactly as it was stored, including a name that is not valid UTF-8.
fn copy_record<W: Write, R: Read>(b: &mut tar::Builder<W>, item: &mut tar::Entry<'_, R>, rename: Option<&str>) -> io::Result<()> {
    let mut h = item.header().clone();
    let kind = crate::formats::tar::kind_of(h.entry_type());
    if h.entry_type() == tar::EntryType::GNUSparse {
        // The sparse map is not copied: the file is stored whole.
        h.set_entry_type(tar::EntryType::Regular);
    }
    // The real size may be in an extended header (always, above 8 GiB, for
    // some programs), which is not copied.
    h.set_size(item.size());
    let whole = h.path_bytes() == item.path_bytes() && h.link_name_bytes() == item.link_name_bytes();
    if rename.is_none() && whole {
        h.set_cksum();
        return b.append(&h, item);
    }
    let name = match rename {
        Some(n) => n.to_owned(),
        None => String::from_utf8_lossy(&item.path_bytes()).into_owned(),
    };
    match kind {
        Some(EntryKind::Link) => {
            let target = item.link_name_bytes().map(|t| String::from_utf8_lossy(&t).into_owned()).unwrap_or_default();
            h.set_size(0);
            b.append_link(&mut h, name, target)
        }
        Some(EntryKind::Dir) => {
            h.set_size(0);
            b.append_data(&mut h, format!("{}/", name.trim_end_matches('/')), io::empty())
        }
        Some(EntryKind::File) | None => b.append_data(&mut h, name, item),
    }
}

/// Puts the file at `path` in the place of a record, with its owner and
/// mode.
fn replace_record<W: Write>(b: &mut tar::Builder<W>, mut h: tar::Header, name: &str, path: &Path, ctl: &Control) -> Result<()> {
    let file = File::open(path)?;
    let meta = file.metadata()?;
    h.set_entry_type(tar::EntryType::Regular);
    h.set_size(meta.len());
    if let Some(t) = create::unix_secs(meta.modified()) {
        h.set_mtime(t.max(0) as u64);
    }
    // The size goes before the data: a file that changes meanwhile is cut
    // or padded, so the records after it stay where they should be.
    let data = create::Counted { inner: BufReader::with_capacity(1 << 20, file), ctl };
    let data = data.take(meta.len()).chain(io::repeat(0)).take(meta.len());
    b.append_data(&mut h, name, data).map_err(|e| create::io_err(e, ctl))
}

fn write_tar(cx: &UpdateCtx, codec: Option<Codec>, skipped: &mut Vec<(PathBuf, SkipCause)>) -> Result<()> {
    let UpdateCtx { archive, entries, out, opts, temp, ctl } = *cx;
    // Kept and replaced entries are written where they were; added items
    // go at the end.
    let mut kept: HashMap<EntryId, &Out> = HashMap::new();
    let mut adds = Vec::new();
    for o in out {
        match o {
            Out::Keep(id, _) | Out::Replace(id, _, _) => {
                kept.insert(*id, o);
            }
            Out::Add { item, .. } => adds.push(item),
        }
    }
    let threads = match opts.threads {
        0 => std::thread::available_parallelism().map_or(1, |n| n.get()),
        n => n,
    };
    let total = std::fs::metadata(archive).map(|m| m.len()).unwrap_or(0) + adds.iter().map(|i| i.size).sum::<u64>();
    ctl.set_totals(total, out.len() as u64);
    let mut b = tar::Builder::new(create::tar::open_out(temp, codec, opts.level, threads)?);
    b.mode(tar::HeaderMode::Complete);

    let (file, _) = crate::formats::open_file(archive)?;
    let counted = create::Counted { inner: file, ctl };
    let input: Box<dyn Read> = match codec {
        None => Box::new(counted),
        Some(c) => c.decoder(counted).map_err(Error::Io)?,
    };
    let map = |e: io::Error| if ctl.is_cancelled() { Error::Cancelled } else { crate::formats::tar::map_tar(e) };
    let mut next_id: EntryId = 0;
    crate::formats::tar::walk(input, ctl, |_, item| {
        if crate::formats::tar::kind_of(item.header().entry_type()).is_none() {
            // Devices and other special records have no entry: copied as
            // they are.
            copy_record(&mut b, item, None).map_err(map)?;
            return Ok(true);
        }
        let id = next_id;
        next_id += 1;
        match kept.get(&id) {
            None | Some(Out::Add { .. }) => return Ok(true), // removed
            Some(Out::Keep(_, name)) => {
                let rename = (**name != *entries[id as usize].path).then_some(name.as_str());
                copy_record(&mut b, item, rename).map_err(map)?;
            }
            Some(Out::Replace(_, name, path)) => replace_record(&mut b, item.header().clone(), name, path, ctl)?,
        }
        ctl.add_entry();
        Ok(true)
    })?;
    let mut report = CreateReport::default();
    for item in adds {
        ctl.check()?;
        create::tar::append_item(&mut b, item, ctl, &mut report)?;
    }
    skipped.extend(report.skipped);
    b.into_inner().map_err(map)?.finish().map_err(map)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context<'a>(archive: &'a Path, entries: &'a [Entry], out: &'a [Out], opts: &'a UpdateOptions, ctl: &'a Control) -> UpdateCtx<'a> {
        UpdateCtx { archive, entries, out, opts, temp: archive, ctl }
    }

    /// The plain content of an encrypted archive must not be next to it, in
    /// a folder that may be shared.
    #[test]
    fn staging_of_encrypted_archives_is_private() {
        let base = std::env::temp_dir().join(format!("kibotos-staging-{}", std::process::id()));
        let (shared, private) = (base.join("shared"), base.join("private"));
        std::fs::create_dir_all(&shared).unwrap();
        let archive = shared.join("a.7z");
        let (opts, ctl) = (UpdateOptions { staging: Some(private.clone()), ..Default::default() }, Control::new());
        let cx = context(&archive, &[], &[], &opts, &ctl);
        let encrypted = StagingDir::create(&cx, true).unwrap();
        assert!(encrypted.0.starts_with(&private) && encrypted.0.is_dir());
        let plain = StagingDir::create(&cx, false).unwrap();
        assert!(plain.0.starts_with(&shared) && plain.0.is_dir());
        drop((encrypted, plain));
        assert_eq!(std::fs::read_dir(&private).unwrap().count() + std::fs::read_dir(&shared).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(base);
    }

    /// A staged file can disappear (an antivirus): the entry must not come
    /// out empty in the new archive.
    #[test]
    fn a_missing_staged_file_is_an_error() {
        let mut e = Entry::new(0, "virus.exe", EntryKind::File);
        e.size = Some(3);
        let (entries, out) = ([e], [Out::Keep(0, "virus.exe".into())]);
        let (opts, ctl) = (UpdateOptions::default(), Control::new());
        let cx = context(Path::new("a.7z"), &entries, &out, &opts, &ctl);
        assert!(sevenz_items(&cx, Path::new("no-such-folder")).is_err());
    }

    #[test]
    fn names_are_checked() {
        assert_eq!(clean_name("a\\b/c").unwrap(), "a/b/c");
        assert!(clean_name("../x").is_err());
        assert!(clean_name("/etc/x").is_err());
        assert!(clean_name("C:/x").is_err());
        assert!(clean_name("").is_err());
        assert!(clean_name("a/CON").is_err());
    }
}
