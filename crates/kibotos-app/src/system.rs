//! Windows' own programs and libraries, always from their real folder. A
//! name without a path ("explorer.exe", "winhttp.dll") is also looked up
//! next to Kibotós and in the current folder: for a program that is run
//! straight from Downloads, anybody's file.

use std::path::PathBuf;

use windows::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories};
use windows::Win32::System::SystemInformation::{GetSystemDirectoryW, GetSystemWindowsDirectoryW};

/// Libraries loaded from now on (delay-loaded ones too) come from System32.
/// The ones loaded with the process are covered by `/DEPENDENTLOADFLAG` in
/// build.rs.
pub fn restrict_dll_search() {
    let _ = unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) };
}

fn folder(read: impl Fn(&mut [u16]) -> u32, usual: &str) -> PathBuf {
    let mut buf = [0u16; 260];
    match read(&mut buf) as usize {
        n if n > 0 && n < buf.len() => PathBuf::from(String::from_utf16_lossy(&buf[..n])),
        _ => PathBuf::from(usual),
    }
}

/// `C:\Windows\System32`.
pub fn system32() -> PathBuf {
    folder(|b| unsafe { GetSystemDirectoryW(Some(b)) }, r"C:\Windows\System32")
}

/// `C:\Windows`.
pub fn windows_dir() -> PathBuf {
    folder(|b| unsafe { GetSystemWindowsDirectoryW(Some(b)) }, r"C:\Windows")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_are_where_expected() {
        for program in [system32().join("cmd.exe"), system32().join("ping.exe"), windows_dir().join("explorer.exe")] {
            assert!(program.is_absolute() && program.is_file(), "{}", program.display());
        }
    }
}
