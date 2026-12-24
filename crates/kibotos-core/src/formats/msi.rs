//! Windows Installer packages (`.msi`). Shown as the files they install,
//! with their real names and folders (from the File, Component and
//! Directory tables), not as the package's internal streams. The data is in
//! cabinets, embedded in the package or next to it.

use std::collections::HashMap;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};

use msi::{Package, PackageType, Select};

use super::cab::Cab;
use super::open_file;
use crate::pump::{Pump, Selection};
use crate::volume::Source;
use crate::{ArchiveReader, Control, Entry, EntryId, EntryKind, Error, ExtractSink, Format, Result};

/// Deepest folder chain followed (the Directory table could hold a cycle).
const MAX_DEPTH: usize = 64;

struct Media {
    last_sequence: i64,
    /// `#name` for a stream in the package, `name` for a file beside it.
    cabinet: Option<String>,
}

pub struct MsiBackend {
    path: PathBuf,
    entries: Vec<Entry>,
    /// Per entry: the cabinet holding it (index into `media`) and its key
    /// (the file's name inside the cabinet).
    keys: Vec<(Option<usize>, String)>,
    media: Vec<Media>,
    len: u64,
}

fn map_err(e: std::io::Error) -> Error {
    Error::from_read(e)
}

/// "SHORT~1|Long name:source" -> Some("Long name"); "." -> None (same folder).
fn target_name(default_dir: &str) -> Option<String> {
    let target = default_dir.split(':').next().unwrap_or(default_dir);
    let long = target.rsplit('|').next().unwrap_or(target);
    (!long.is_empty() && long != ".").then(|| long.to_owned())
}

/// "SHORT~1.TXT|Long name.txt" -> "Long name.txt".
fn long_name(file_name: &str) -> &str {
    file_name.rsplit('|').next().unwrap_or(file_name)
}

/// A text column. Columns are looked up by name in the package's own table
/// definitions, so any of them may be missing.
fn text(row: &msi::Row, col: &str) -> Option<String> {
    row.has_column(col).then(|| row[col].as_str().map(str::to_owned)).flatten()
}

fn int(row: &msi::Row, col: &str) -> Option<i32> {
    row.has_column(col).then(|| row[col].as_int()).flatten()
}

impl MsiBackend {
    pub fn open(path: &Path) -> Result<MsiBackend> {
        let (file, len) = open_file(path)?;
        let mut pkg = Package::open(file).map_err(map_err)?;
        if pkg.package_type() != PackageType::Installer {
            return Err(Error::Unsupported("Windows Installer patch or transform".into()));
        }

        // Directory -> (parent, name in the target tree).
        let mut dirs: HashMap<String, (Option<String>, Option<String>)> = HashMap::new();
        if pkg.has_table("Directory") {
            for row in pkg.select_rows(Select::table("Directory")).map_err(map_err)? {
                let Some(id) = text(&row, "Directory") else { continue };
                let parent = text(&row, "Directory_Parent").filter(|p| *p != id);
                let name = if parent.is_none() { None } else { text(&row, "DefaultDir").and_then(|d| target_name(&d)) };
                dirs.insert(id, (parent, name));
            }
        }
        let mut dir_path: HashMap<String, String> = HashMap::new();
        let mut resolve = |id: &str| -> String {
            if let Some(p) = dir_path.get(id) {
                return p.clone();
            }
            let mut parts = Vec::new();
            let mut cur = Some(id.to_owned());
            for _ in 0..MAX_DEPTH {
                let Some(c) = cur else { break };
                let Some((parent, name)) = dirs.get(&c) else { break };
                if let Some(n) = name {
                    parts.push(n.clone());
                }
                cur = parent.clone();
            }
            parts.reverse();
            let p = parts.join("/");
            dir_path.insert(id.to_owned(), p.clone());
            p
        };

        let mut component_dir: HashMap<String, String> = HashMap::new();
        if pkg.has_table("Component") {
            for row in pkg.select_rows(Select::table("Component")).map_err(map_err)? {
                if let (Some(c), Some(d)) = (text(&row, "Component"), text(&row, "Directory_")) {
                    component_dir.insert(c, d);
                }
            }
        }

        let mut media = Vec::new();
        if pkg.has_table("Media") {
            for row in pkg.select_rows(Select::table("Media")).map_err(map_err)? {
                let last_sequence = int(&row, "LastSequence").map_or(0, i64::from);
                media.push(Media { last_sequence, cabinet: text(&row, "Cabinet").filter(|c| !c.is_empty()) });
            }
        }
        media.sort_by_key(|m| m.last_sequence);

        let mut entries = Vec::new();
        let mut keys = Vec::new();
        if pkg.has_table("File") {
            for row in pkg.select_rows(Select::table("File")).map_err(map_err)? {
                let (Some(key), Some(name)) = (text(&row, "File"), text(&row, "FileName")) else { continue };
                let folder = text(&row, "Component_").and_then(|c| component_dir.get(&c).cloned());
                let folder = folder.map(|d| resolve(&d)).unwrap_or_default();
                let path = if folder.is_empty() { long_name(&name).to_owned() } else { format!("{folder}/{}", long_name(&name)) };
                let sequence = int(&row, "Sequence").map_or(0, i64::from);
                let cabinet = media.iter().position(|m| m.last_sequence >= sequence).filter(|&m| media[m].cabinet.is_some());
                let mut e = Entry::new(entries.len(), &path, EntryKind::File);
                e.size = int(&row, "FileSize").map(|s| u64::from(s as u32));
                entries.push(e);
                keys.push((cabinet, key));
            }
        }
        Ok(MsiBackend { path: path.to_owned(), entries, keys, media, len })
    }

    /// The file of a cabinet that is not inside the package. Its name comes
    /// from the package, so it could point anywhere: only the package's own
    /// folder, and what is below it, may be read.
    fn beside(&self, cabinet: &str) -> Result<PathBuf> {
        let folder = self.path.parent().unwrap_or(Path::new(""));
        let file = crate::safety::safe_join(folder, cabinet)
            .map_err(|_| Error::Corrupt(format!("unsafe cabinet path: {cabinet}")))?;
        if !file.is_file() {
            return Err(Error::MissingVolume(cabinet.to_owned()));
        }
        Ok(file)
    }

    /// Extracts the wanted entries held by one cabinet.
    fn extract_cabinet<R: Read + Seek>(
        &self,
        mut reader: R,
        wanted: &[usize],
        pump: &mut Pump,
        sink: &mut dyn ExtractSink,
    ) -> Result<()> {
        let cab = Cab::parse(&mut reader)?;
        let by_name: HashMap<&str, usize> = cab.files.iter().enumerate().map(|(i, f)| (f.name.as_str(), i)).collect();
        let mut to_entry = HashMap::new();
        let mut files = Vec::with_capacity(wanted.len());
        for &id in wanted {
            let key = self.keys[id].1.as_str();
            let i = by_name
                .get(key)
                .copied()
                .or_else(|| cab.files.iter().position(|f| f.name.eq_ignore_ascii_case(key)))
                .ok_or_else(|| Error::Corrupt(format!("{key} is missing from its cabinet")))?;
            to_entry.insert(i, id);
            files.push(i);
        }
        cab.extract(&mut reader, &files, |i, data| {
            // The size in the File table is only informative (it is wrong
            // in some packages): the cabinet knows the real one.
            let mut entry = self.entries[to_entry[&i]].clone();
            entry.size = Some(u64::from(cab.files[i].size));
            pump.run(&entry, data, sink, &Error::from_read)
        })
    }
}

impl ArchiveReader for MsiBackend {
    fn format(&self) -> Format {
        Format::Msi
    }

    fn entries(&self) -> &[Entry] {
        &self.entries
    }

    fn set_password(&mut self, _password: Option<&str>) {}

    fn extract(&mut self, ids: &[EntryId], sink: &mut dyn ExtractSink, ctl: &Control) -> Result<()> {
        let sel = Selection::new(ids, &self.entries, ctl)?;
        let mut by_cabinet: Vec<Vec<usize>> = vec![Vec::new(); self.media.len()];
        for id in (0..self.entries.len()).filter(|&i| sel.contains(i)) {
            match self.keys[id].0 {
                Some(m) => by_cabinet[m].push(id),
                None => return Err(Error::Unsupported("file not stored in the package".into())),
            }
        }
        // Cabinets beside the package count for the compression ratio.
        let mut total = self.len;
        let mut external: HashMap<usize, PathBuf> = HashMap::new();
        for m in (0..self.media.len()).filter(|&m| !by_cabinet[m].is_empty()) {
            let name = self.media[m].cabinet.as_deref().unwrap_or_default();
            if !name.starts_with('#') {
                let file = self.beside(name)?;
                total += std::fs::metadata(&file)?.len();
                external.insert(m, file);
            }
        }
        let mut pump = Pump::new(ctl, total);
        let mut pkg: Option<Package<std::io::BufReader<Source>>> = None;
        for (m, wanted) in by_cabinet.iter().enumerate().filter(|(_, w)| !w.is_empty()) {
            if let Some(file) = external.get(&m) {
                self.extract_cabinet(open_file(file)?.0, wanted, &mut pump, sink)?;
                continue;
            }
            let stream = self.media[m].cabinet.as_deref().and_then(|c| c.strip_prefix('#')).unwrap_or_default();
            if pkg.is_none() {
                pkg = Some(Package::open(open_file(&self.path)?.0).map_err(map_err)?);
            }
            let reader = pkg.as_mut().unwrap().read_stream(stream).map_err(map_err)?;
            self.extract_cabinet(reader, wanted, &mut pump, sink)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cabinets_outside_the_folder_are_refused() {
        let dir = std::env::temp_dir().join(format!("kibotos-msi-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("inside")).unwrap();
        std::fs::write(dir.join("secret.cab"), b"x").unwrap();
        std::fs::write(dir.join("inside/data.cab"), b"x").unwrap();
        let msi = MsiBackend { path: dir.join("inside/a.msi"), entries: vec![], keys: vec![], media: vec![], len: 0 };
        assert_eq!(msi.beside("data.cab").unwrap(), dir.join("inside").join("data.cab"));
        assert!(matches!(msi.beside("gone.cab"), Err(Error::MissingVolume(_))));
        let absolute = dir.join("secret.cab").display().to_string();
        for name in ["../secret.cab", "..\\secret.cab", "\\\\server\\share\\x.cab", absolute.as_str(), "C:secret.cab", "NUL"] {
            assert!(matches!(msi.beside(name), Err(Error::Corrupt(_))), "{name}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn names() {
        assert_eq!(target_name("PROGRA~1|Program Files:PFiles").as_deref(), Some("Program Files"));
        assert_eq!(target_name(".:Src"), None);
        assert_eq!(target_name("bin").as_deref(), Some("bin"));
        assert_eq!(long_name("README~1.TXT|Read me.txt"), "Read me.txt");
        assert_eq!(long_name("a.dll"), "a.dll");
    }
}
