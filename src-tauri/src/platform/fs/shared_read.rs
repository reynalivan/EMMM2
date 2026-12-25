//! Shared-mode file readers that never block Windows renames or toggles.
//!
//! On Windows, opening a mod preview or `.ini` with default sharing denies
//! `DELETE` access, which makes concurrent folder rename/toggle/move fail with
//! `ERROR_SHARING_VIOLATION` (32). Opening with `FILE_SHARE_READ |
//! FILE_SHARE_WRITE | FILE_SHARE_DELETE` avoids self-inflicted locks.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

/// Open `path` for reading with full read/write/delete sharing on Windows.
pub fn open_shared_read(path: &Path) -> io::Result<File> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        };
        std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .open(path)
    }
    #[cfg(not(target_os = "windows"))]
    {
        File::open(path)
    }
}

/// Read up to `max_bytes` from `path` using [`open_shared_read`].
/// If `max_bytes` is `None`, reads the entire file.
pub fn read_bytes_shared(path: &Path, max_bytes: Option<u64>) -> io::Result<Vec<u8>> {
    let file = open_shared_read(path)?;
    let mut bytes = Vec::new();
    match max_bytes {
        Some(limit) => {
            file.take(limit).read_to_end(&mut bytes)?;
        }
        None => {
            let mut reader = file;
            reader.read_to_end(&mut bytes)?;
        }
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn reads_full_and_capped_bytes() {
        let tmp = TempDir::new().expect("tempdir");
        let file_path = tmp.path().join("sample.ini");
        std::fs::write(&file_path, b"[Section]\nkey = ctrl a\n").expect("write");

        let full = read_bytes_shared(&file_path, None).expect("full read");
        assert_eq!(full, b"[Section]\nkey = ctrl a\n");

        let capped = read_bytes_shared(&file_path, Some(9)).expect("capped read");
        assert_eq!(capped, b"[Section]");
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn shared_read_does_not_block_concurrent_rename() {
        let tmp = TempDir::new().expect("tempdir");
        let src = tmp.path().join("lock_test.ini");
        let dst = tmp.path().join("lock_test_renamed.ini");
        std::fs::write(&src, b"hello").expect("write");

        let _handle = open_shared_read(&src).expect("open shared");
        std::fs::rename(&src, &dst).expect("rename while shared read handle is open");
        assert!(dst.exists());
    }
}
