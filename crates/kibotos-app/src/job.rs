//! An extraction running on a worker thread, shared by the main window and
//! the context-menu modes.
//!
//! The worker owns its own `ArchiveReader` (it reopens the archive), so the
//! UI never blocks on it. It reports back to a window with two messages:
//! `WM_APP_EXTRACTED` (posted when done) and `WM_APP_CONFLICT` (sent, and
//! waited for, when a file already exists).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use kibotos_core::zone::Zone;
use kibotos_core::{
    ArchiveReader, Conflict, Control, DiskSink, Entry, EntryId, EntryKind, Error, ExtractReport, ExtractSink, OpenOptions,
    Overwrite, Timestamp,
};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SendMessageW, WM_APP};

use crate::{dialogs, progress};

pub const WM_APP_EXTRACTED: u32 = WM_APP + 3;
/// Sent (blocking) by the worker: "this file exists, what now?"
pub const WM_APP_CONFLICT: u32 = WM_APP + 4;

/// Where the files go.
#[derive(Clone, Debug)]
pub enum Dest {
    /// Exactly this folder.
    Folder(PathBuf),
    /// "Extract here": straight into `parent` when the archive holds a
    /// single item at its root, otherwise into `parent\<folder_name>` so
    /// many loose files are not scattered.
    Smart { parent: PathBuf, folder_name: String },
}

impl Dest {
    /// Folder shown to the user before the archive has been read.
    pub fn shown(&self) -> &Path {
        match self {
            Dest::Folder(p) | Dest::Smart { parent: p, .. } => p,
        }
    }
}

pub struct ExtractJob {
    pub archive: PathBuf,
    /// The archive already open, if there is a copy of the reader to spare
    /// (see `ArchiveReader::duplicate`); otherwise the worker opens it.
    pub reader: Option<Box<dyn ArchiveReader>>,
    pub password: Option<String>,
    /// `None` extracts everything.
    pub ids: Option<Vec<EntryId>>,
    /// Archive folders stripped from paths, so selected items land by
    /// name (empty keeps full paths). See `DiskSink::bases`.
    pub bases: Vec<String>,
    pub dest: Dest,
    /// Check the password on one small encrypted entry before writing.
    pub verify: bool,
    /// Open this extracted file afterwards (double-click on a file).
    pub open_after: Option<PathBuf>,
    /// With `open_after`: show Windows' "Open with" list instead.
    pub open_with: bool,
}

impl ExtractJob {
    /// Everything in `archive`, into `dest`.
    pub fn new(archive: PathBuf, dest: Dest) -> ExtractJob {
        ExtractJob {
            archive,
            reader: None,
            password: None,
            ids: None,
            bases: Vec::new(),
            dest,
            verify: true,
            open_after: None,
            open_with: false,
        }
    }
}

pub struct ExtractDone {
    pub job: ExtractJob,
    /// The folder actually used (resolved from `Dest`).
    pub dest: PathBuf,
    pub result: kibotos_core::Result<ExtractReport>,
    /// What an extraction that failed or was cancelled had written: the
    /// files and folders it created, so they can be removed.
    pub partial: Option<ExtractReport>,
    pub secs: f64,
}

/// Removes what a cancelled extraction created: its new files, then its
/// new folders if they are empty (deepest first). Files that existed before
/// were never listed, so nothing of the user's is touched. Returns how many
/// files could not be removed.
pub fn undo(report: &ExtractReport) -> usize {
    let mut failed = 0;
    for f in &report.created_files {
        if f.exists() && std::fs::remove_file(f).is_err() {
            failed += 1;
        }
    }
    for d in report.created_dirs.iter().rev() {
        let _ = std::fs::remove_dir(d);
    }
    failed
}

/// After an extraction that was cancelled or failed (`why`): says how many
/// files it left and offers to remove them (keeping them is the default).
/// Returns whether they were removed.
pub fn offer_undo(owner: HWND, why: &Error, partial: Option<&ExtractReport>, dest: &Path) -> bool {
    use crate::strings::{self, t};
    let Some(report) = partial.filter(|r| !r.created_files.is_empty() || !r.created_dirs.is_empty()) else { return false };
    const DELETE: i32 = 100;
    const KEEP: i32 = 101;
    let cancelled = matches!(why, Error::Cancelled);
    let title = if cancelled { t::UNDO_TITLE } else { t::UNDO_TITLE_ERROR };
    let choice = dialogs::choose(
        owner,
        title,
        &strings::undo_main(report.created_files.len(), cancelled),
        &strings::undo_text(&dest.display().to_string()),
        &[(KEEP, t::UNDO_KEEP), (DELETE, t::UNDO_DELETE)],
    );
    if choice != DELETE {
        return false;
    }
    let failed = undo(report);
    if failed > 0 {
        let icon = windows::Win32::UI::WindowsAndMessaging::MB_ICONWARNING;
        dialogs::message(owner, title, &strings::undo_failed(failed), icon);
    }
    true
}

struct ConflictQuery {
    target: PathBuf,
    size: Option<u64>,
    modified: Option<Timestamp>,
}

/// Folder name for an archive: "fotos.zip" -> "fotos",
/// "copia.tar.gz" -> "copia", "serie.part1.rar" -> "serie".
pub fn folder_name(archive: &Path) -> String {
    let file = archive.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut name = file.as_str();
    // "fotos.7z.001" -> "fotos.7z", "fotos.z01" -> "fotos" (split archives).
    if kibotos_core::is_part_name(name) {
        if let Some((stem, ext)) = name.rsplit_once('.') {
            if !stem.is_empty() {
                name = stem;
                if !ext.bytes().all(|b| b.is_ascii_digit()) {
                    // .z01 and .r00 parts already lost the archive extension.
                    name = name.trim_end_matches('.');
                }
            }
        }
    }
    // Strip archive extensions, at most two (".tar.gz"): the ones Kibotós
    // opens, but ".001" (dealt with above), and some long forms.
    let known = |ext: &str| {
        let opens = crate::file_types::EXTENSIONS.iter().filter(|e| **e != "001");
        opens.chain(&["gzip", "bzip2", "zstd"]).any(|e| e.eq_ignore_ascii_case(ext))
    };
    for _ in 0..2 {
        match name.rsplit_once('.') {
            Some((stem, ext)) if !stem.is_empty() && known(ext) => name = stem,
            _ => break,
        }
    }
    // "serie.part1" -> "serie"
    if let Some((stem, part)) = name.rsplit_once('.') {
        let p = part.to_ascii_lowercase();
        if !stem.is_empty() && p.starts_with("part") && p[4..].chars().all(|c| c.is_ascii_digit()) && p.len() > 4 {
            name = stem;
        }
    }
    let name = name.trim_end_matches(['.', ' ']);
    if name.is_empty() || name.eq_ignore_ascii_case(&file) {
        // No archive extension: the folder would collide with the file.
        format!("{file} (extraído)")
    } else {
        name.to_string()
    }
}

/// Number of distinct items at the archive root ("a/x", "a/y", "b" -> 2).
pub fn root_items(entries: &[Entry]) -> usize {
    let mut roots = std::collections::HashSet::new();
    for e in entries {
        let first = e.path.trim_start_matches('/').split('/').next().unwrap_or("");
        if !first.is_empty() {
            roots.insert(first.to_lowercase());
            if roots.len() > 1 {
                break;
            }
        }
    }
    roots.len()
}

/// Discards data: used to test a password on one small entry.
struct NullSink;

impl ExtractSink for NullSink {
    fn begin(&mut self, _: &Entry) -> kibotos_core::Result<Option<Box<dyn std::io::Write + '_>>> {
        Ok(Some(Box::new(std::io::sink())))
    }
    fn finish(&mut self, _: &Entry) -> kibotos_core::Result<()> {
        Ok(())
    }
}

/// Largest entry decoded only to check the password before extracting. With
/// nothing smaller to try, the extraction itself tells.
const MAX_TEST: u64 = 16 << 20;

/// Decodes the smallest encrypted file among `ids` (`None`: all of them), so
/// that a wrong password is reported before anything is written. Nothing is
/// checked if it is larger than `max`.
pub fn verify_password(reader: &mut dyn ArchiveReader, ids: Option<&[EntryId]>, max: u64, ctl: &Control) -> kibotos_core::Result<()> {
    let size = |e: &Entry| e.size.unwrap_or(u64::MAX);
    let smallest = |entries: &mut dyn Iterator<Item = &Entry>| {
        entries.filter(|e| e.encrypted && e.kind == EntryKind::File).min_by_key(|e| size(e)).filter(|e| size(e) <= max).map(|e| e.id)
    };
    let entries = reader.entries();
    let id = match ids {
        Some(ids) => smallest(&mut ids.iter().filter_map(|&id| entries.get(id as usize))),
        None => smallest(&mut entries.iter()),
    };
    if let Some(id) = id {
        reader.extract(&[id], &mut NullSink, ctl)?;
        // It does not count as progress.
        ctl.restart();
    }
    Ok(())
}

fn conflict_from_code(code: isize) -> Conflict {
    match code {
        1 => Conflict::Replace,
        2 => Conflict::Skip,
        3 => Conflict::ReplaceAll,
        4 => Conflict::SkipAll,
        _ => Conflict::Cancel,
    }
}

fn conflict_code(c: Conflict) -> isize {
    match c {
        Conflict::Replace => 1,
        Conflict::Skip => 2,
        Conflict::ReplaceAll => 3,
        Conflict::SkipAll => 4,
        Conflict::Cancel => 5,
    }
}

/// Handles `WM_APP_CONFLICT` on the UI thread: asks on top of the progress
/// window (shown now if it was still hidden).
///
/// # Safety
/// `lp` must be the `LPARAM` of a `WM_APP_CONFLICT` sent by [`spawn`].
pub unsafe fn answer_conflict(fallback_owner: HWND, lp: LPARAM) -> isize {
    let q = unsafe { &*(lp.0 as *const ConflictQuery) };
    let owner = progress::show_now().unwrap_or(fallback_owner);
    conflict_code(dialogs::ask_conflict(owner, &q.target, q.size, q.modified))
}

/// Takes ownership of the result posted with `WM_APP_EXTRACTED`.
///
/// # Safety
/// `lp` must be the `LPARAM` of a `WM_APP_EXTRACTED` posted by [`spawn`],
/// and this must be called once per message.
pub unsafe fn take_done(lp: LPARAM) -> ExtractDone {
    *unsafe { Box::from_raw(lp.0 as *mut ExtractDone) }
}

/// Asks the UI thread what to do with a file that exists, and waits.
fn ask_target(target: isize, path: &Path, entry: &Entry) -> Conflict {
    let q = ConflictQuery { target: path.to_path_buf(), size: entry.size, modified: entry.modified };
    let answer = unsafe { SendMessageW(HWND(target as _), WM_APP_CONFLICT, None, Some(LPARAM(&q as *const _ as isize))) };
    conflict_from_code(answer.0)
}

/// Extracts `job` on this thread. `target` answers the questions.
fn extract(target: isize, mut job: ExtractJob, ctl: &Control) -> ExtractDone {
    let t0 = Instant::now();
    let mut dest = job.dest.shown().to_path_buf();
    let mut partial = None;
    let reader = job.reader.take();
    let result = (|| {
        let mut reader = match reader {
            Some(r) => r,
            None => kibotos_core::open_with(&job.archive, &OpenOptions { password: job.password.clone() }, ctl)?,
        };
        let ids = match &job.ids {
            Some(ids) => ids.clone(),
            None => (0..reader.entries().len() as EntryId).collect(),
        };
        if let Dest::Smart { parent, folder_name } = &job.dest {
            dest = if root_items(reader.entries()) > 1 { parent.join(folder_name) } else { parent.clone() };
        }
        if job.verify {
            verify_password(reader.as_mut(), Some(&ids), MAX_TEST, ctl)?;
        }
        // Mark of the Web: what comes out of a downloaded archive is as
        // much from the internet as the archive.
        let zone = kibotos_core::zone::read(&job.archive).map(|data| Zone { data });
        let ask = Box::new(move |path: &Path, entry: &Entry| ask_target(target, path, entry));
        let mut sink = DiskSink::new(&dest).bases(&job.bases).overwrite(Overwrite::Ask).on_conflict(ask).zone(zone);
        let extracted = reader.extract(&ids, &mut sink, ctl);
        let (report, written) = sink.close_with_report();
        match extracted.and(written) {
            Ok(()) => Ok(report),
            Err(e) => {
                partial = Some(report);
                Err(e)
            }
        }
    })();
    ExtractDone { job, dest, result, partial, secs: t0.elapsed().as_secs_f64() }
}

/// Runs `job` on a worker thread. `target` receives the messages.
pub fn spawn(target: HWND, job: ExtractJob, ctl: Arc<Control>) {
    let target = target.0 as isize;
    std::thread::spawn(move || {
        let done = Box::into_raw(Box::new(extract(target, job, &ctl)));
        unsafe {
            if PostMessageW(Some(HWND(target as _)), WM_APP_EXTRACTED, WPARAM(0), LPARAM(done as isize)).is_err() {
                drop(Box::from_raw(done));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use kibotos_core::EntryKind;

    #[test]
    fn folder_names() {
        let f = |s: &str| folder_name(Path::new(s));
        assert_eq!(f(r"C:\x\fotos.zip"), "fotos");
        assert_eq!(f(r"C:\x\copia.tar.gz"), "copia");
        assert_eq!(f(r"C:\x\copia.TGZ"), "copia");
        assert_eq!(f(r"C:\x\serie.part1.rar"), "serie");
        assert_eq!(f(r"C:\x\fotos.7z.001"), "fotos");
        assert_eq!(f(r"C:\x\fotos.z01"), "fotos");
        assert_eq!(f(r"C:\x\copia.tar.gz.002"), "copia");
        assert_eq!(f(r"C:\x\notas.v2.zip"), "notas.v2");
        assert_eq!(f(r"C:\x\copia.tar.zstd"), "copia");
        assert_eq!(f(r"C:\x\disco.iso"), "disco");
        assert_eq!(f(r"C:\x\sin-extension"), "sin-extension (extraído)");
        assert_eq!(f(r"C:\x\.zip"), ".zip (extraído)");
    }

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kibotos-job-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn archive(dir: &Path, password: Option<&str>) -> PathBuf {
        std::fs::write(dir.join("a.txt"), b"one").unwrap();
        std::fs::write(dir.join("b.txt"), b"two").unwrap();
        let out = dir.join("x.zip");
        let opts = kibotos_core::CreateOptions { password: password.map(str::to_owned), ..Default::default() };
        kibotos_core::create(&out, &[dir.join("a.txt"), dir.join("b.txt")], &opts, &Control::new()).unwrap();
        out
    }

    #[test]
    fn wrong_passwords_are_found_before_writing() {
        let dir = dir("password");
        let archive = archive(&dir, Some("right"));
        let check = |password: &str, max: u64| {
            let mut r = kibotos_core::open(&archive, &OpenOptions { password: Some(password.into()) }).unwrap();
            verify_password(r.as_mut(), None, max, &Control::new())
        };
        assert!(check("right", u64::MAX).is_ok());
        assert!(matches!(check("wrong", u64::MAX), Err(Error::WrongPassword)));
        assert!(check("wrong", 1).is_ok(), "nothing small enough to check");

        let job = ExtractJob { password: Some("wrong".into()), ..ExtractJob::new(archive, Dest::Folder(dir.join("out"))) };
        let done = extract(0, job, &Control::new());
        assert!(matches!(done.result, Err(Error::WrongPassword)));
        assert!(done.partial.is_none() && !dir.join("out").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The disk filling up, a file in use...: what was written has to be
    /// known, to offer to remove it.
    #[test]
    fn a_failed_extraction_can_be_undone() {
        let dir = dir("undo");
        let archive = archive(&dir, None);
        let out = dir.join("out");
        // There is no window to ask, so the file that exists stops it.
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("mine.txt"), b"mine").unwrap();
        std::fs::write(out.join("b.txt"), b"in use").unwrap();
        let done = extract(0, ExtractJob::new(archive, Dest::Folder(out.clone())), &Control::new());
        assert!(done.result.is_err());
        let partial = done.partial.expect("what was written");
        assert_eq!(partial.created_files, [out.join("a.txt")]);
        assert_eq!(undo(&partial), 0);
        assert!(!out.join("a.txt").exists());
        assert_eq!(std::fs::read(out.join("mine.txt")).unwrap(), b"mine");
        assert_eq!(std::fs::read(out.join("b.txt")).unwrap(), b"in use");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn root_item_count() {
        let e = |p: &str| Entry::new(0, p, EntryKind::File);
        assert_eq!(root_items(&[e("a/x"), e("a/y"), e("A/z")]), 1);
        assert_eq!(root_items(&[e("a/x"), e("b")]), 2);
        assert_eq!(root_items(&[e("solo.txt")]), 1);
        assert_eq!(root_items(&[]), 0);
    }
}
