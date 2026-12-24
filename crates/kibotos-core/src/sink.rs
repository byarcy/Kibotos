use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::hash::{BuildHasher, RandomState};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime};

use crate::safety::{UnsafeReason, safe_join};
use crate::zone::Zone;
use crate::{Entry, EntryKind, Error, Result, Timestamp};

/// Receives extracted entries. Backends call `begin` for each selected entry
/// in archive order, write its data to the returned writer, then call
/// `finish` (on success) or `abort` (on any error or cancellation).
pub trait ExtractSink {
    /// Returns a writer for the entry's data, or `None` to skip it
    /// (directories, blocked paths, existing files...). `finish`/`abort` are
    /// only called when a writer was returned.
    fn begin(&mut self, entry: &Entry) -> Result<Option<Box<dyn Write + '_>>>;

    /// The entry was written completely.
    fn finish(&mut self, entry: &Entry) -> Result<()>;

    /// Writing the entry failed or was cancelled; remove partial output.
    fn abort(&mut self, _entry: &Entry) {}
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Overwrite {
    /// Replace existing files.
    #[default]
    Always,
    /// Keep existing files and skip the entry.
    Never,
    /// Ask the conflict callback (see [`DiskSink::on_conflict`]).
    Ask,
}

/// Answer to "this file already exists".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Conflict {
    Replace,
    Skip,
    ReplaceAll,
    SkipAll,
    /// Stop the extraction.
    Cancel,
}

pub type ConflictFn = Box<dyn FnMut(&Path, &Entry) -> Conflict + Send>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SkipReason {
    Unsafe(UnsafeReason),
    /// Links are not created in v0.1.
    Link,
    Exists,
}

#[derive(Clone, Debug)]
pub struct Skipped {
    pub path: String,
    pub reason: SkipReason,
}

/// What a [`DiskSink`] did.
#[derive(Clone, Debug, Default)]
pub struct ExtractReport {
    pub files: u64,
    pub dirs: u64,
    pub bytes: u64,
    pub skipped: Vec<Skipped>,
    /// Files that did not exist before and were written (not replaced
    /// ones), so a cancelled extraction can be undone without touching
    /// anything that was already there.
    pub created_files: Vec<PathBuf>,
    /// Folders this extraction created, parents before children.
    pub created_dirs: Vec<PathBuf>,
}

impl ExtractReport {
    /// Entries refused for safety (unsafe paths, links), as opposed to
    /// files the user chose to keep.
    pub fn blocked(&self) -> impl Iterator<Item = &Skipped> {
        self.skipped.iter().filter(|s| s.reason != SkipReason::Exists)
    }
}

/// Files up to this size are buffered and written by the writer pool.
const SMALL_FILE: u64 = 256 * 1024;
/// Jobs queued per writer thread (bounds memory to about
/// threads * QUEUE * SMALL_FILE).
const QUEUE: usize = 32;

/// How a file gets to its final name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    /// Nothing had that name.
    New,
    /// A file that was there before the extraction is being replaced: it
    /// stays intact until the new one is complete.
    Replaces,
    /// The archive holds this path more than once: the last one stays.
    Repeats,
}

enum Current {
    None,
    /// A large file: written under a temporary name next to its target,
    /// renamed when complete.
    File { path: PathBuf, target: Target, part: PathBuf, w: BufWriter<File> },
    Memory { path: PathBuf, target: Target, data: Vec<u8> },
}

/// The temporary name a file is written under: `name.kibotos-part`.
/// If the process is killed mid-file (power cut, forced shutdown), what is
/// left is clearly unfinished instead of a truncated file under its real
/// name; an existing file being replaced stays intact until the new one is
/// complete.
pub(crate) fn part_path(target: &Path) -> PathBuf {
    const SUFFIX: &str = ".kibotos-part";
    let name = target.file_name().unwrap_or_default();
    let mut part = name.to_os_string();
    let units = name.to_string_lossy().encode_utf16().count();
    if units + SUFFIX.len() > crate::safety::MAX_NAME {
        // The name is almost as long as Windows allows: shorten it.
        let short: String = name.to_string_lossy().chars().take(100).collect();
        part = format!("{short}~{units}").into();
    }
    part.push(SUFFIX);
    target.with_file_name(part)
}

/// Creates a file that already carries the mark, so its content never
/// exists without it.
fn create_marked(path: &Path, zone: Option<&Zone>) -> io::Result<File> {
    let file = File::create(path)?;
    if let Some(z) = zone {
        // FAT32 and some network shares cannot store it.
        let _ = z.apply(path);
    }
    Ok(file)
}

/// Writes entries below a destination folder, after validating each path.
///
/// Creating a file on Windows is expensive (file system metadata, antivirus
/// scan on close), so extracting many small files is dominated by per-file
/// cost, not by decompression. Small files are therefore buffered in memory
/// and written by a pool of threads, so those costs overlap. Large files
/// stream straight to disk from the extraction thread.
///
/// Call [`DiskSink::close`] at the end to wait for pending writes and get
/// any write error.
pub struct DiskSink {
    dest: PathBuf,
    /// Archive folders stripped from entry paths, longest first.
    bases: Vec<String>,
    overwrite: Overwrite,
    on_conflict: Option<ConflictFn>,
    created: HashSet<PathBuf>,
    /// Folders this sink created: they started empty, so files written into
    /// them cannot overwrite anything and need no existence check.
    fresh: HashSet<PathBuf>,
    /// Files written so far: the hash of the path on disk, ignoring case,
    /// and the hash of the path in the archive. Two entries can end up on
    /// the same file, and the second must not silently destroy the first.
    written: HashMap<u64, u64>,
    hasher: RandomState,
    current: Current,
    pool: Option<WriterPool>,
    threads: usize,
    zone: Option<Arc<Zone>>,
    pub report: ExtractReport,
}

impl DiskSink {
    pub fn new(dest: impl Into<PathBuf>) -> DiskSink {
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(2, 8);
        DiskSink {
            dest: dest.into(),
            bases: Vec::new(),
            overwrite: Overwrite::Always,
            on_conflict: None,
            created: HashSet::new(),
            fresh: HashSet::new(),
            written: HashMap::new(),
            hasher: RandomState::new(),
            current: Current::None,
            pool: None,
            threads,
            zone: None,
            report: ExtractReport::default(),
        }
    }

    pub fn overwrite(mut self, mode: Overwrite) -> Self {
        self.overwrite = mode;
        self
    }

    /// Callback for [`Overwrite::Ask`]. Called on the extraction thread.
    pub fn on_conflict(mut self, f: ConflictFn) -> Self {
        self.on_conflict = Some(f);
        self
    }

    /// Copies the archive's Mark of the Web onto extracted files.
    pub fn zone(mut self, zone: Option<Zone>) -> Self {
        self.zone = zone.map(Arc::new);
        self
    }

    /// Number of writer threads for small files (0 writes everything on the
    /// extraction thread).
    pub fn writer_threads(mut self, n: usize) -> Self {
        self.threads = n;
        self
    }

    /// Strips this archive folder (e.g. `"docs/2026"`) from entry paths, so
    /// extracting from inside a folder does not recreate its parents.
    pub fn base(self, folder: &str) -> Self {
        self.bases([folder])
    }

    /// Like [`DiskSink::base`] for a selection taken from several folders
    /// (filter results): each entry loses the longest base it starts with,
    /// so every selected item lands in the destination by its own name.
    pub fn bases<S: AsRef<str>>(mut self, folders: impl IntoIterator<Item = S>) -> Self {
        self.bases = folders
            .into_iter()
            .map(|f| f.as_ref().trim_matches('/').to_string())
            .filter(|f| !f.is_empty())
            .map(|f| format!("{f}/"))
            .collect();
        self.bases.sort_by_key(|b| std::cmp::Reverse(b.len()));
        self.bases.dedup();
        self
    }

    /// Waits for queued writes and returns the report, or the first write
    /// error.
    pub fn close(self) -> Result<ExtractReport> {
        let (report, result) = self.close_with_report();
        result.map(|()| report)
    }

    /// Like [`DiskSink::close`], but says what was written even when a
    /// write failed, so that it can be undone.
    pub fn close_with_report(mut self) -> (ExtractReport, Result<()>) {
        let result = self.wait_for_writes();
        (std::mem::take(&mut self.report), result)
    }

    /// Waits until every queued file is on disk.
    fn wait_for_writes(&mut self) -> Result<()> {
        self.pool.take().map_or(Ok(()), WriterPool::join)
    }

    fn skip(&mut self, entry: &Entry, reason: SkipReason) -> Result<Option<Box<dyn Write + '_>>> {
        self.report.skipped.push(Skipped { path: entry.path.to_string(), reason });
        Ok(None)
    }

    fn ensure_dir(&mut self, dir: &Path) -> io::Result<()> {
        if self.created.contains(dir) {
            return Ok(());
        }
        // One check per new folder instead of one per file. New folders are
        // also what a cancelled extraction can remove.
        let mut new_dirs = Vec::new();
        for anc in dir.ancestors() {
            if self.created.contains(anc) || anc.exists() {
                break;
            }
            self.fresh.insert(anc.to_path_buf());
            new_dirs.push(anc.to_path_buf());
        }
        fs::create_dir_all(dir)?;
        self.report.created_dirs.extend(new_dirs.into_iter().rev());
        // Cache every ancestor so siblings do not hit the file system again.
        for anc in dir.ancestors() {
            if anc == self.dest || !self.created.insert(anc.to_path_buf()) {
                break;
            }
        }
        Ok(())
    }

    /// Applies the overwrite policy to a file that exists. `Ok(false)` means
    /// skip the entry.
    fn may_replace(&mut self, path: &Path, entry: &Entry) -> Result<bool> {
        match self.overwrite {
            Overwrite::Always => return Ok(true),
            Overwrite::Never => return Ok(false),
            Overwrite::Ask => {}
        }
        let Some(ask) = self.on_conflict.as_mut() else { return Ok(true) };
        match ask(path, entry) {
            Conflict::Replace => Ok(true),
            Conflict::Skip => Ok(false),
            Conflict::ReplaceAll => {
                self.overwrite = Overwrite::Always;
                Ok(true)
            }
            Conflict::SkipAll => {
                self.overwrite = Overwrite::Never;
                Ok(false)
            }
            Conflict::Cancel => Err(Error::Cancelled),
        }
    }

    /// Key of a path on disk. Windows ignores case; upper case also joins a
    /// few letters it tells apart, which only costs a check on the disk.
    fn disk_key(&self, path: &Path) -> u64 {
        self.hasher.hash_one(path.to_string_lossy().to_uppercase())
    }

    /// Decides what happens with a file's name, asking if needed. `None`
    /// means skip the entry.
    fn claim(&mut self, path: &Path, entry: &Entry) -> Result<Option<Target>> {
        let earlier = self.written.get(&self.disk_key(path)).copied();
        if earlier.is_some() {
            // The file with that name may still be in the queue.
            self.wait_for_writes()?;
            if earlier == Some(self.hasher.hash_one(&*entry.path)) {
                // The same path again: tar archives that were added to work
                // this way, the last one counts.
                return Ok(Some(Target::Repeats));
            }
            // "README" and "readme", or names that differ only in characters
            // Windows cannot store: another file, treated as any conflict.
        } else if path.parent().is_some_and(|p| self.fresh.contains(p)) {
            return Ok(Some(Target::New));
        }
        if !path.exists() {
            return Ok(Some(Target::New));
        }
        Ok(self.may_replace(path, entry)?.then_some(Target::Replaces))
    }

    /// Takes note of a file that was written (or is in the queue).
    fn record(&mut self, path: PathBuf, target: Target, entry: &Entry) {
        let (disk, inside) = (self.disk_key(&path), self.hasher.hash_one(&*entry.path));
        self.written.insert(disk, inside);
        if target == Target::New {
            self.report.created_files.push(path);
        }
        self.report.files += 1;
        self.report.bytes += entry.size.unwrap_or(0);
    }
}

impl ExtractSink for DiskSink {
    fn begin(&mut self, entry: &Entry) -> Result<Option<Box<dyn Write + '_>>> {
        if let Some(pool) = &self.pool {
            pool.check()?;
        }
        let path: &str = &entry.path;
        let rel = self.bases.iter().find_map(|b| path.strip_prefix(b.as_str())).unwrap_or(path);
        let target = match safe_join(&self.dest, rel) {
            Ok(p) => p,
            Err(r) => return self.skip(entry, SkipReason::Unsafe(r)),
        };
        match entry.kind {
            EntryKind::Link => self.skip(entry, SkipReason::Link),
            EntryKind::Dir => {
                self.ensure_dir(&target)?;
                self.report.dirs += 1;
                Ok(None)
            }
            EntryKind::File => {
                if let Some(parent) = target.parent() {
                    self.ensure_dir(parent)?;
                }
                let Some(kind) = self.claim(&target, entry)? else {
                    return self.skip(entry, SkipReason::Exists);
                };
                let small = self.threads > 0 && entry.size.is_some_and(|s| s <= SMALL_FILE);
                self.current = if small {
                    let data = Vec::with_capacity(entry.size.unwrap_or(0) as usize);
                    Current::Memory { path: target, target: kind, data }
                } else {
                    let part = part_path(&target);
                    let file = create_marked(&part, self.zone.as_deref())?;
                    Current::File { path: target, target: kind, part, w: BufWriter::with_capacity(256 * 1024, file) }
                };
                Ok(Some(match &mut self.current {
                    Current::Memory { data, .. } => Box::new(data),
                    Current::File { w, .. } => Box::new(w),
                    Current::None => unreachable!(),
                }))
            }
        }
    }

    fn finish(&mut self, entry: &Entry) -> Result<()> {
        let mtime = entry.modified.and_then(|t| {
            to_system_time(match t {
                Timestamp::Utc(s) => s,
                Timestamp::Local(s) => crate::time::local_to_utc(s),
            })
        });
        match std::mem::replace(&mut self.current, Current::None) {
            Current::None => {}
            Current::File { path, target, part, w } => {
                let written = w.into_inner().map_err(|e| e.into_error()).map(|file| {
                    if let Some(t) = mtime {
                        let _ = file.set_modified(t);
                    }
                });
                // Complete: it takes its real name (replacing an older file).
                if let Err(e) = written.and_then(|()| fs::rename(&part, &path)) {
                    let _ = fs::remove_file(&part);
                    return Err(Error::Io(e));
                }
                self.record(path, target, entry);
            }
            Current::Memory { path, target, data } => {
                let threads = self.threads;
                let pool = self.pool.get_or_insert_with(|| WriterPool::new(threads));
                pool.submit(Job { path: path.clone(), target, data, mtime, zone: self.zone.clone() })?;
                self.record(path, target, entry);
            }
        }
        Ok(())
    }

    fn abort(&mut self, _entry: &Entry) {
        if let Current::File { part, w, .. } = std::mem::replace(&mut self.current, Current::None) {
            drop(w);
            let _ = fs::remove_file(part);
        }
    }
}

impl Drop for DiskSink {
    fn drop(&mut self) {
        // Pending small files are complete; finish writing them.
        if let Some(pool) = self.pool.take() {
            let _ = pool.join();
        }
    }
}

struct Job {
    path: PathBuf,
    target: Target,
    data: Vec<u8>,
    mtime: Option<SystemTime>,
    zone: Option<Arc<Zone>>,
}

impl Job {
    fn write(self) -> io::Result<()> {
        // A new file can be written in place: if that fails, it is removed.
        let part = (self.target != Target::New).then(|| part_path(&self.path));
        let to = part.as_deref().unwrap_or(&self.path);
        let written = create_marked(to, self.zone.as_deref()).and_then(|mut f| {
            f.write_all(&self.data)?;
            // Last: the mark and the data change the modification time.
            if let Some(t) = self.mtime {
                let _ = f.set_modified(t);
            }
            Ok(())
        });
        let done = written.and_then(|()| part.as_ref().map_or(Ok(()), |p| fs::rename(p, &self.path)));
        done.inspect_err(|_| {
            let _ = fs::remove_file(to);
        })
    }
}

struct WriterPool {
    senders: Vec<SyncSender<Job>>,
    /// Thread that got the last file.
    next: usize,
    handles: Vec<JoinHandle<()>>,
    error: Arc<Mutex<Option<io::Error>>>,
}

impl WriterPool {
    fn new(threads: usize) -> WriterPool {
        let error = Arc::new(Mutex::new(None));
        let mut senders = Vec::new();
        let mut handles = Vec::new();
        for _ in 0..threads.max(1) {
            let (tx, rx) = sync_channel::<Job>(QUEUE);
            let error = Arc::clone(&error);
            senders.push(tx);
            handles.push(std::thread::spawn(move || {
                for job in rx {
                    if let Err(e) = job.write() {
                        let mut slot = error.lock().unwrap_or_else(|p| p.into_inner());
                        slot.get_or_insert(e);
                    }
                }
            }));
        }
        WriterPool { senders, next: 0, handles, error }
    }

    /// Queues a file. Files of the same archive that end up on the same path
    /// never wait here together (see `DiskSink::claim`), so any thread will
    /// do: they take turns.
    fn submit(&mut self, job: Job) -> Result<()> {
        self.check()?;
        self.next = (self.next + 1) % self.senders.len();
        self.senders[self.next].send(job).map_err(|_| Error::Io(io::Error::other("writer thread stopped")))
    }

    fn check(&self) -> Result<()> {
        let mut slot = self.error.lock().unwrap_or_else(|p| p.into_inner());
        match slot.take() {
            Some(e) => Err(Error::Io(e)),
            None => Ok(()),
        }
    }

    fn join(self) -> Result<()> {
        drop(self.senders);
        for h in self.handles {
            let _ = h.join();
        }
        let mut slot = self.error.lock().unwrap_or_else(|p| p.into_inner());
        match slot.take() {
            Some(e) => Err(Error::Io(e)),
            None => Ok(()),
        }
    }
}

fn to_system_time(unix: i64) -> Option<SystemTime> {
    if unix >= 0 {
        SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(unix as u64))
    } else {
        SystemTime::UNIX_EPOCH.checked_sub(Duration::from_secs(unix.unsigned_abs()))
    }
}

/// Collects file contents in memory, keyed by entry path. Used by tests and
/// for small previews.
#[derive(Debug, Default)]
pub struct MemorySink {
    pub files: HashMap<String, Vec<u8>>,
    pub dirs: Vec<String>,
    current: Vec<u8>,
}

impl MemorySink {
    pub fn new() -> MemorySink {
        MemorySink::default()
    }
}

impl ExtractSink for MemorySink {
    fn begin(&mut self, entry: &Entry) -> Result<Option<Box<dyn Write + '_>>> {
        if entry.is_dir() {
            self.dirs.push(entry.path.to_string());
            return Ok(None);
        }
        self.current.clear();
        Ok(Some(Box::new(&mut self.current)))
    }

    fn finish(&mut self, entry: &Entry) -> Result<()> {
        self.files.insert(entry.path.to_string(), std::mem::take(&mut self.current));
        Ok(())
    }

    fn abort(&mut self, _entry: &Entry) {
        self.current.clear();
    }
}
