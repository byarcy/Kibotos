//! 7z writer. Files are sorted by extension (similar content compresses
//! better together) and packed into solid blocks that are compressed in
//! parallel, one block per thread; the blocks are written in order. Files
//! larger than a block are streamed alone with multi-threaded LZMA2.
//!
//! LZMA2 at high levels needs a lot of memory per thread (about eleven
//! times the dictionary), so the thread count is capped by a memory budget.

use std::fs::File;
use std::io::{self, BufWriter, Cursor};
use std::path::{Path, PathBuf};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::Duration;

use sevenz_rust2::encoder_options::{AesEncoderOptions, Lzma2Options};
use sevenz_rust2::{ArchiveEntry, ArchiveWriter, EncoderConfiguration, EncoderMethod, NtTime, Password, SourceReader, prepare_block};

use super::{Counted, CreateOptions, CreateReport, Item, Level, SkipCause, io_err, threads};
use crate::{Control, Error, Result};

/// Memory the parallel LZMA2 encoders may use together.
const MEMORY_BUDGET: u64 = 1536 << 20;

fn preset(level: Level) -> u32 {
    match level {
        Level::Store => 0,
        Level::Fast => 1,
        Level::Normal => 5,
        Level::Maximum => 9,
    }
}

fn map_err(e: sevenz_rust2::Error, ctl: &Control) -> Error {
    match e {
        sevenz_rust2::Error::Io(e, _) => io_err(e, ctl),
        other if ctl.is_cancelled() => {
            let _ = other;
            Error::Cancelled
        }
        other => Error::Io(io::Error::other(other.to_string())),
    }
}

/// x86/x64 machine code: compressed better after the BCJ filter turns
/// relative call/jump addresses into absolute ones (as 7-Zip does).
const EXECUTABLE: &[&str] = &["exe", "dll", "sys", "ocx", "cpl", "scr", "drv", "efi", "com", "ax", "pyd", "node"];

fn is_executable(name: &str) -> bool {
    EXECUTABLE.iter().any(|e| extension(name).eq_ignore_ascii_case(e))
}

/// The coder chain: optional AES-256, LZMA2 (or plain copy) and, for
/// programs, BCJ. Data flows through it from the last coder to the first.
fn methods_with(opts: &CreateOptions, lzma2: Option<Lzma2Options>, bcj: bool) -> Vec<EncoderConfiguration> {
    let mut m = Vec::new();
    if let Some(pw) = opts.password.as_deref().filter(|p| !p.is_empty()) {
        m.push(AesEncoderOptions::new(Password::from(pw)).into());
    }
    let compress = lzma2.is_some();
    m.push(match lzma2 {
        Some(o) => o.into(),
        None => EncoderConfiguration::new(EncoderMethod::COPY),
    });
    if bcj && compress {
        m.push(EncoderConfiguration::new(EncoderMethod::BCJ_X86_FILTER));
    }
    m
}

fn entry(item: &Item) -> ArchiveEntry {
    let mut e = if item.dir { ArchiveEntry::new_directory(&item.name) } else { ArchiveEntry::new_file(&item.name) };
    if let Some(t) = item.modified {
        let ticks = (t + 11_644_473_600).max(0) as u64 * 10_000_000;
        e.has_last_modified_date = true;
        e.last_modified_date = NtTime::from(ticks);
    }
    e.has_windows_attributes = true;
    e.windows_attributes = item.attributes;
    e
}

/// The result of compressing one block on a worker thread.
struct Done {
    block: std::result::Result<sevenz_rust2::PreparedBlock, sevenz_rust2::Error>,
    skipped: Vec<(PathBuf, SkipCause)>,
    files: u64,
    bytes: u64,
}

fn compress_block(block: &[&Item], methods: Arc<Vec<EncoderConfiguration>>, ctl: &Control) -> Done {
    let mut entries = Vec::with_capacity(block.len());
    let mut readers = Vec::with_capacity(block.len());
    let mut skipped = Vec::new();
    let mut bytes = 0;
    for item in block {
        if ctl.is_cancelled() {
            break;
        }
        match std::fs::read(&item.path) {
            Ok(data) => {
                bytes += data.len() as u64;
                let mut e = entry(item);
                e.size = data.len() as u64;
                entries.push(e);
                readers.push(SourceReader::new(Counted { inner: Cursor::new(data), ctl }));
            }
            Err(e) => skipped.push((item.path.clone(), SkipCause::Unreadable(e.to_string()))),
        }
    }
    let files = entries.len() as u64;
    Done { block: prepare_block(methods, entries, readers), skipped, files, bytes }
}

/// Files compressed together.
struct Block<'a> {
    /// Programs, which get the BCJ filter.
    exe: bool,
    items: Vec<&'a Item>,
}

/// Cuts the small files into solid blocks of about `target` bytes, sorted by
/// extension; programs get blocks of their own.
fn plan_blocks(mut small: Vec<&Item>, target: u64) -> Vec<Block<'_>> {
    small.sort_by(|a, b| {
        (is_executable(&a.name), extension(&a.name), &a.name).cmp(&(is_executable(&b.name), extension(&b.name), &b.name))
    });
    let mut blocks: Vec<Block> = Vec::new();
    let mut size = 0;
    for item in small {
        let exe = is_executable(&item.name);
        if blocks.last().is_none_or(|b| b.exe != exe) || size + item.size > target {
            blocks.push(Block { exe, items: Vec::new() });
            size = 0;
        }
        size += item.size;
        blocks.last_mut().unwrap().items.push(item);
    }
    blocks
}

/// Keeps the workers at most `ahead` blocks past the one being written,
/// which bounds the memory held by finished blocks.
struct Window {
    ahead: usize,
    /// Blocks written, and whether to give up.
    state: Mutex<(usize, bool)>,
    moved: Condvar,
}

impl Window {
    fn new(ahead: usize) -> Window {
        Window { ahead, state: Mutex::new((0, false)), moved: Condvar::new() }
    }

    /// Waits until block `i` may be compressed. False: stop working.
    fn wait_for(&self, i: usize, ctl: &Control) -> bool {
        let mut state = self.state.lock().unwrap();
        loop {
            let (written, stop) = *state;
            if stop || ctl.is_cancelled() {
                return false;
            }
            if i < written + self.ahead {
                return true;
            }
            // A cancellation does not wake anyone up: look now and then.
            state = self.moved.wait_timeout(state, Duration::from_millis(100)).unwrap().0;
        }
    }

    fn update(&self, change: impl FnOnce(&mut (usize, bool))) {
        change(&mut self.state.lock().unwrap());
        self.moved.notify_all();
    }
}

/// An archive being written.
struct Writer<'a> {
    w: ArchiveWriter<BufWriter<File>>,
    opts: &'a CreateOptions,
    ctl: &'a Control,
    report: &'a mut CreateReport,
}

impl Writer<'_> {
    /// Folders and empty files, which carry no data.
    fn empty_items<'i>(&mut self, items: impl Iterator<Item = &'i Item>) -> Result<()> {
        for item in items {
            self.ctl.check()?;
            self.w.push_archive_entry::<&[u8]>(entry(item), None).map_err(|e| map_err(e, self.ctl))?;
            if item.dir {
                self.report.dirs += 1;
            } else {
                self.ctl.add_entry();
                self.report.files += 1;
            }
        }
        Ok(())
    }

    /// Files larger than a block: one by one, streamed. They are split into
    /// independent chunks compressed on all threads.
    fn large_files(&mut self, items: &[&Item], lzma2: Option<Lzma2Options>) -> Result<()> {
        for item in items {
            self.ctl.check()?;
            let file = match File::open(&item.path) {
                Ok(f) => f,
                Err(e) => {
                    self.report.skipped.push((item.path.clone(), SkipCause::Unreadable(e.to_string())));
                    continue;
                }
            };
            let reader = Counted { inner: io::BufReader::with_capacity(1 << 20, file), ctl: self.ctl };
            self.w.set_content_methods(methods_with(self.opts, lzma2.clone(), is_executable(&item.name)));
            self.w.push_archive_entry(entry(item), Some(reader)).map_err(|e| map_err(e, self.ctl))?;
            self.ctl.add_entry();
            self.report.files += 1;
            self.report.bytes_in += item.size;
        }
        Ok(())
    }

    /// Small files: a pool of workers compresses the blocks while this
    /// thread writes them in order.
    fn blocks(&mut self, blocks: &[Block], lzma2: Option<Lzma2Options>, workers: usize) -> Result<()> {
        let ctl = self.ctl;
        let plain = Arc::new(methods_with(self.opts, lzma2.clone(), false));
        let with_bcj = Arc::new(methods_with(self.opts, lzma2, true));
        let next = AtomicUsize::new(0);
        let window = Window::new(workers * 2);
        let (tx, rx) = mpsc::channel::<(usize, Done)>();
        std::thread::scope(|s| {
            for _ in 0..workers.min(blocks.len()) {
                let tx = tx.clone();
                let (next, window, plain, with_bcj) = (&next, &window, &plain, &with_bcj);
                s.spawn(move || {
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(block) = blocks.get(i) else { break };
                        ctl.pause_point();
                        if !window.wait_for(i, ctl) {
                            break;
                        }
                        let methods = Arc::clone(if block.exe { with_bcj } else { plain });
                        if tx.send((i, compress_block(&block.items, methods, ctl))).is_err() {
                            break;
                        }
                    }
                });
            }
            drop(tx);
            let result = self.write_in_order(blocks.len(), &rx, &window);
            // After an error the workers must stop too, or this scope would
            // wait for them forever.
            window.update(|state| state.1 = true);
            result
        })
    }

    fn write_in_order(&mut self, count: usize, rx: &mpsc::Receiver<(usize, Done)>, window: &Window) -> Result<()> {
        let mut early = BTreeMap::new();
        for want in 0..count {
            let done = loop {
                if let Some(d) = early.remove(&want) {
                    break d;
                }
                // Without workers left there was a cancellation.
                let (i, d) = rx.recv().map_err(|_| Error::Cancelled)?;
                early.insert(i, d);
            };
            self.ctl.check()?;
            self.report.skipped.extend(done.skipped);
            let block = done.block.map_err(|e| map_err(e, self.ctl))?;
            self.w.push_prepared_block(block).map_err(|e| map_err(e, self.ctl))?;
            window.update(|state| state.0 = want + 1);
            for _ in 0..done.files {
                self.ctl.add_entry();
            }
            self.report.files += done.files;
            self.report.bytes_in += done.bytes;
        }
        Ok(())
    }
}

pub(crate) fn write(temp: &Path, items: &[Item], opts: &CreateOptions, ctl: &Control, report: &mut CreateReport) -> Result<()> {
    let level = preset(opts.level);
    let store = opts.level == Level::Store;
    let dict = u64::from(lzma_rust2::Lzma2Options::with_preset(level).lzma_options.dict_size);
    let per_thread = if store { 1 } else { dict * 11 + (16 << 20) };
    let workers = threads(opts).min((MEMORY_BUDGET / per_thread) as usize).max(1);
    // Four dictionaries, like 7-Zip's LZMA2 blocks: smaller blocks would
    // add parallelism but cost more ratio than they save time (measured).
    let block_target = if store { 64 << 20 } else { (dict * 4).max(8 << 20) };
    let one_thread = (!store).then(|| Lzma2Options::from_level(level));
    let all_threads = (!store).then(|| Lzma2Options::from_level_mt(level, threads(opts) as u32, block_target));

    let mut w = ArchiveWriter::new(BufWriter::with_capacity(1 << 20, File::create(temp)?)).map_err(|e| map_err(e, ctl))?;
    w.set_content_methods(methods_with(opts, all_threads.clone(), false));
    if opts.password.as_deref().is_some_and(|p| !p.is_empty()) {
        w.set_encrypt_header(opts.encrypt_names);
    }
    let mut out = Writer { w, opts, ctl, report };
    out.empty_items(items.iter().filter(|i| i.dir || i.size == 0))?;
    let (small, large): (Vec<&Item>, Vec<&Item>) = items.iter().filter(|i| !i.dir && i.size > 0).partition(|i| i.size <= block_target);
    out.large_files(&large, all_threads)?;
    out.blocks(&plan_blocks(small, block_target), one_thread, workers)?;
    out.w.finish().map_err(|e| io_err(e, ctl))?;
    Ok(())
}

fn extension(name: &str) -> &str {
    let file = name.rsplit('/').next().unwrap_or(name);
    file.rfind('.').map_or("", |i| &file[i + 1..])
}
