//! tar, plain or compressed. Tar has no central index: listing a plain tar
//! seeks from header to header, but a compressed tar must be decompressed
//! from start to end to be listed. This affects every archive manager.

use std::cell::Cell;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::SystemTime;

use tar::EntryType;

use super::open_file;
use crate::pump::{Pump, Selection};
use crate::{ArchiveReader, Codec, Control, Entry, EntryId, EntryKind, Error, ExtractSink, Format, Result, Timestamp};

/// Most bytes the records that describe one entry (long names, extended
/// headers, sparse maps) may take. They are read into memory, and a few KB
/// of compressed data can expand to many GB of them.
const MAX_METADATA: u64 = 16 << 20;
/// Longest path or link target listed.
const MAX_NAME: usize = 64 << 10;
/// Most memory the whole list may take.
const MAX_LIST: usize = 2 << 30;

pub struct TarBackend {
    path: PathBuf,
    codec: Option<Codec>,
    entries: Arc<Vec<Entry>>,
    /// Entry id -> position in the tar entry stream.
    ordinals: Arc<Vec<u32>>,
    len: u64,
    /// Size and date of the file when it was listed.
    stamp: Option<(u64, SystemTime)>,
}

fn stamp(path: &Path) -> Option<(u64, SystemTime)> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.len(), m.modified().ok()?))
}

pub(crate) fn map_tar(e: io::Error) -> Error {
    match e.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied | io::ErrorKind::OutOfMemory => Error::Io(e),
        _ => Error::Corrupt(e.to_string()),
    }
}

/// The stream the `tar` crate reads from. It stops when cancelled, and when
/// more than `budget` bytes are read while looking for the next entry.
pub(crate) struct Guarded<'c, R> {
    inner: R,
    ctl: &'c Control,
    budget: Rc<Cell<u64>>,
}

impl<R: Read> Read for Guarded<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.ctl.pause_point();
        if self.ctl.is_cancelled() {
            return Err(io::Error::other("cancelled"));
        }
        let left = self.budget.get();
        if left == 0 && !buf.is_empty() {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "tar metadata record too large"));
        }
        let max = buf.len().min(usize::try_from(left).unwrap_or(usize::MAX));
        let n = self.inner.read(&mut buf[..max])?;
        self.budget.set(left - n as u64);
        Ok(n)
    }
}

impl<R: Seek> Seek for Guarded<'_, R> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.inner.seek(to)
    }
}

/// Bytes an entry's data takes in the stream.
fn stored_size<R: Read>(item: &tar::Entry<'_, R>) -> u64 {
    match item.header().entry_type() {
        // `size` is the size of the whole file, holes included.
        EntryType::GNUSparse => item.header().entry_size().unwrap_or(0),
        _ => item.size(),
    }
}

/// Visits tar entries in order until `f` returns `false`. `skips`: data that
/// `f` does not read is read and dropped to get to the next header (the
/// stream cannot seek), so it counts too.
fn walk_entries<'c, R: Read>(
    entries: tar::Entries<'_, Guarded<'c, R>>,
    budget: &Cell<u64>,
    skips: bool,
    ctl: &Control,
    mut f: impl FnMut(u32, &mut tar::Entry<'_, Guarded<'c, R>>) -> Result<bool>,
) -> Result<()> {
    for (ordinal, item) in entries.enumerate() {
        let mut item = item.map_err(|e| if ctl.is_cancelled() { Error::Cancelled } else { map_tar(e) })?;
        let stored = stored_size(&item);
        budget.set(u64::MAX);
        if !f(ordinal as u32, &mut item)? {
            break;
        }
        let unread = if skips { stored.saturating_sub(u64::MAX - budget.get()) } else { 0 };
        budget.set(unread.saturating_add(MAX_METADATA));
    }
    Ok(())
}

/// Visits the entries of a tar stream (see [`Guarded`]).
pub(crate) fn walk<'c, R: Read>(
    r: R,
    ctl: &'c Control,
    f: impl FnMut(u32, &mut tar::Entry<'_, Guarded<'c, R>>) -> Result<bool>,
) -> Result<()> {
    let budget = Rc::new(Cell::new(MAX_METADATA));
    let mut ar = tar::Archive::new(Guarded { inner: r, ctl, budget: Rc::clone(&budget) });
    walk_entries(ar.entries().map_err(map_tar)?, &budget, true, ctl, f)
}

/// Like [`walk`], for a tar that is not compressed: it seeks over the data.
fn walk_seek<'c, R: Read + Seek>(
    r: R,
    ctl: &'c Control,
    f: impl FnMut(u32, &mut tar::Entry<'_, Guarded<'c, R>>) -> Result<bool>,
) -> Result<()> {
    let budget = Rc::new(Cell::new(MAX_METADATA));
    let mut ar = tar::Archive::new(Guarded { inner: r, ctl, budget: Rc::clone(&budget) });
    walk_entries(ar.entries_with_seek().map_err(map_tar)?, &budget, false, ctl, f)
}

/// The entries as they are listed.
struct List {
    plain: bool,
    entries: Vec<Entry>,
    ordinals: Vec<u32>,
    memory: usize,
}

impl List {
    fn add(&mut self, ordinal: u32, item: &dyn TarItem) -> Result<bool> {
        let Some(e) = item.to_entry(self.entries.len(), self.plain)? else { return Ok(true) };
        self.memory += size_of::<Entry>() + e.path.len() + e.link_target.as_ref().map_or(0, |t| t.len());
        if self.memory > MAX_LIST {
            return Err(Error::Unsupported("too many files in the tar".into()));
        }
        self.entries.push(e);
        self.ordinals.push(ordinal);
        Ok(true)
    }
}

impl TarBackend {
    pub fn open(path: &Path, codec: Option<Codec>, ctl: &Control) -> Result<TarBackend> {
        let stamp = stamp(path);
        let (file, len) = open_file(path)?;
        let mut list = List { plain: codec.is_none(), entries: Vec::new(), ordinals: Vec::new(), memory: 0 };
        match codec {
            None => walk_seek(file, ctl, |o, it| list.add(o, it))?,
            Some(c) => walk(c.file_decoder(file)?, ctl, |o, it| list.add(o, it))?,
        }
        let (entries, ordinals) = (Arc::new(list.entries), Arc::new(list.ordinals));
        Ok(TarBackend { path: path.to_owned(), codec, entries, ordinals, len, stamp })
    }
}

/// The entry kind of a tar record; `None` for records that are not listed
/// (devices, FIFOs, metadata records). Entry ids count listed records only.
pub(crate) fn kind_of(t: EntryType) -> Option<EntryKind> {
    match t {
        EntryType::Regular | EntryType::Continuous | EntryType::GNUSparse => Some(EntryKind::File),
        EntryType::Directory => Some(EntryKind::Dir),
        EntryType::Symlink | EntryType::Link => Some(EntryKind::Link),
        _ => None,
    }
}

/// Object-safe view of `tar::Entry<R>` for any reader type.
trait TarItem: Read {
    fn to_entry(&self, id: usize, plain: bool) -> Result<Option<Entry>>;
}

impl<R: Read> TarItem for tar::Entry<'_, R> {
    fn to_entry(&self, id: usize, plain: bool) -> Result<Option<Entry>> {
        let header = self.header();
        let Some(kind) = kind_of(header.entry_type()) else { return Ok(None) };
        let path = self.path_bytes();
        let link = if kind == EntryKind::Link { self.link_name_bytes() } else { None };
        if path.len() > MAX_NAME || link.as_ref().is_some_and(|l| l.len() > MAX_NAME) {
            return Err(Error::Corrupt("tar entry name too long".into()));
        }
        let mut e = Entry::new(id, &String::from_utf8_lossy(&path), kind);
        if kind == EntryKind::File {
            e.size = Some(self.size());
            e.packed = plain.then(|| self.size());
        }
        e.modified = header.mtime().ok().map(|t| Timestamp::Utc(t as i64));
        e.link_target = link.map(|b| String::from_utf8_lossy(&b).into());
        Ok(Some(e))
    }
}

impl ArchiveReader for TarBackend {
    fn format(&self) -> Format {
        Format::Tar(self.codec)
    }

    fn entries(&self) -> &[Entry] {
        &self.entries
    }

    fn set_password(&mut self, _password: Option<&str>) {}

    fn extract(&mut self, ids: &[EntryId], sink: &mut dyn ExtractSink, ctl: &Control) -> Result<()> {
        let mut sel = Selection::new(ids, &self.entries, ctl)?;
        if sel.remaining == 0 {
            return Ok(());
        }
        let mut pump = Pump::new(ctl, self.len);
        // Ordinal -> entry id for the requested entries.
        let mut by_ordinal = std::collections::HashMap::new();
        for (id, &ord) in self.ordinals.iter().enumerate() {
            if sel.contains(id) {
                by_ordinal.insert(ord, id);
            }
        }
        let entries = &self.entries;
        let mut visit = |ordinal: u32, item: &mut dyn TarItem| -> Result<bool> {
            ctl.check()?;
            let Some(&id) = by_ordinal.get(&ordinal) else { return Ok(true) };
            pump.run(&entries[id], item, sink, &map_tar)?;
            Ok(!sel.done(id))
        };
        let (file, _) = open_file(&self.path)?;
        match self.codec {
            None => walk_seek(file, ctl, |o, it| visit(o, it)),
            Some(c) => walk(c.file_decoder(file)?, ctl, |o, it| visit(o, it)),
        }
    }

    fn duplicate(&self) -> Option<Box<dyn ArchiveReader>> {
        let unchanged = self.stamp.is_some() && stamp(&self.path) == self.stamp;
        unchanged.then(|| {
            Box::new(TarBackend {
                path: self.path.clone(),
                codec: self.codec,
                entries: Arc::clone(&self.entries),
                ordinals: Arc::clone(&self.ordinals),
                len: self.len,
                stamp: self.stamp,
            }) as Box<dyn ArchiveReader>
        })
    }
}
