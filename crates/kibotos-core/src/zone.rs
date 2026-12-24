//! Mark of the Web: Windows records where a downloaded file came from in a
//! `Zone.Identifier` alternate data stream. If an archive carries it, every
//! file extracted from it must carry it too, or SmartScreen and Office
//! Protected View would be bypassed simply by putting a file in a ZIP.
//!
//! There is no list of "risky" types: any such list misses some (Python and
//! PowerShell modules, OneNote, theme or library files...) and Windows adds
//! more, so the mark goes on everything.

use std::ffi::OsString;
use std::io;
use std::path::Path;

/// The mark to copy onto extracted files.
#[derive(Clone, Debug)]
pub struct Zone {
    pub data: Vec<u8>,
}

fn stream(path: &Path) -> OsString {
    let mut s = path.as_os_str().to_owned();
    s.push(":Zone.Identifier");
    s
}

/// Reads the Mark of the Web of a file, if it has one.
pub fn read(archive: &Path) -> Option<Vec<u8>> {
    if !cfg!(windows) {
        return None;
    }
    std::fs::read(stream(archive)).ok().filter(|d| !d.is_empty())
}

impl Zone {
    /// Copies the mark onto `file`. It fails on file systems without
    /// streams (FAT32, some network shares), which cannot store it.
    ///
    /// This counts as writing the file: set its modification time after.
    pub fn apply(&self, file: &Path) -> io::Result<()> {
        std::fs::write(stream(file), &self.data)
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn copies_mark() {
        let dir = std::env::temp_dir().join(format!("kibotos-zone-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let archive = dir.join("a.zip");
        std::fs::write(&archive, b"zip").unwrap();
        assert!(read(&archive).is_none());
        std::fs::write(stream(&archive), b"[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
        let zone = Zone { data: read(&archive).unwrap() };
        for name in ["setup.EXE", "notes.txt", "module.py", "no-extension"] {
            let file = dir.join(name);
            std::fs::write(&file, b"x").unwrap();
            zone.apply(&file).unwrap();
            assert_eq!(read(&file).unwrap(), b"[ZoneTransfer]\r\nZoneId=3\r\n", "{name}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
