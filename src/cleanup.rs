//! User-triggered cleanup: `%TEMP%`, the Recycle Bin and Roblox logs.
//!
//! Nothing here runs on its own: the app only calls these after the user
//! confirms. Deletion never leaves the folder it was given, never follows
//! symlinks or junctions, and skips anything changed recently or in use.

use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

/// Files changed more recently than this are left alone (apps may still need them).
pub const MIN_AGE: Duration = Duration::from_secs(24 * 3600);

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Usage {
    pub bytes: u64,
    pub files: u64,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Cleaned {
    pub freed: u64,
    pub removed: u64,
    /// Old enough to delete, but in use or locked.
    pub skipped: u64,
    /// Changed within `MIN_AGE`, so kept on purpose.
    pub kept: u64,
}

pub fn temp_dir() -> PathBuf {
    std::env::temp_dir()
}

pub fn roblox_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("Roblox"))
}

pub fn roblox_logs_dir() -> Option<PathBuf> {
    roblox_dir().map(|d| d.join("logs"))
}

/// Total size of the files under `dir`. Links are not followed.
pub fn usage(dir: &Path) -> Usage {
    let mut u = Usage::default();
    let Ok(rd) = fs::read_dir(dir) else { return u };
    for e in rd.flatten() {
        let Ok(m) = fs::symlink_metadata(e.path()) else { continue };
        if m.file_type().is_symlink() {
            continue;
        } else if m.is_dir() {
            let s = usage(&e.path());
            u.bytes += s.bytes;
            u.files += s.files;
        } else {
            u.bytes += m.len();
            u.files += 1;
        }
    }
    u
}

/// Deletes everything inside `dir` (never `dir` itself) last changed more than `min_age` ago.
pub fn clean_dir(dir: &Path, min_age: Duration) -> Cleaned {
    let mut c = Cleaned::default();
    let Ok(rd) = fs::read_dir(dir) else { return c };
    let now = SystemTime::now();
    // A file dated in the future counts as recent.
    let old = |m: &fs::Metadata| m.modified().ok().and_then(|t| now.duration_since(t).ok()).is_some_and(|age| age >= min_age);
    for e in rd.flatten() {
        let path = e.path();
        let Ok(m) = fs::symlink_metadata(&path) else { continue };
        if m.file_type().is_symlink() {
            // Junctions count as symlinks on Windows: skipping them keeps deletion inside `dir`.
            continue;
        }
        if m.is_dir() {
            let was_old = old(&m);
            let sub = clean_dir(&path, min_age);
            c.freed += sub.freed;
            c.removed += sub.removed;
            c.skipped += sub.skipped;
            c.kept += sub.kept;
            if was_old {
                let _ = fs::remove_dir(&path); // only succeeds once it is empty
            }
        } else if !old(&m) {
            c.kept += 1;
        } else if fs::remove_file(&path).is_ok() {
            c.freed += m.len();
            c.removed += 1;
        } else {
            c.skipped += 1;
        }
    }
    c
}

#[repr(C)]
struct ShQueryRbInfo {
    cb_size: u32,
    size: i64,
    num_items: i64,
}

#[link(name = "shell32")]
extern "system" {
    fn SHQueryRecycleBinW(root: *const u16, info: *mut ShQueryRbInfo) -> i32;
    fn SHEmptyRecycleBinW(hwnd: isize, root: *const u16, flags: u32) -> i32;
}

#[link(name = "ole32")]
extern "system" {
    fn CoInitializeEx(reserved: *mut std::ffi::c_void, coinit: u32) -> i32;
}

/// Shell Recycle Bin calls can stall on a worker thread that never joined COM, so join it first.
fn com_ready() {
    const COINIT_APARTMENTTHREADED: u32 = 0x2;
    // SAFETY: per-thread init; repeat calls return S_FALSE and are harmless. Never uninitialised: the thread is short-lived.
    unsafe { CoInitializeEx(std::ptr::null_mut(), COINIT_APARTMENTTHREADED) };
}

/// Size and item count of the Recycle Bin across all drives.
pub fn recycle_bin() -> Option<Usage> {
    com_ready();
    let mut info = ShQueryRbInfo { cb_size: std::mem::size_of::<ShQueryRbInfo>() as u32, size: 0, num_items: 0 };
    // SAFETY: documented Win32 call filling a caller-owned struct whose cbSize is set.
    let hr = unsafe { SHQueryRecycleBinW(std::ptr::null(), &mut info) };
    (hr >= 0).then(|| Usage { bytes: info.size.max(0) as u64, files: info.num_items.max(0) as u64 })
}

/// Permanently empties the Recycle Bin. Call only after the user confirmed in the app.
pub fn empty_recycle_bin() -> bool {
    const SHERB_NOCONFIRMATION: u32 = 0x1; // the app already asked
    const SHERB_NOPROGRESSUI: u32 = 0x2;
    const SHERB_NOSOUND: u32 = 0x4;
    const E_UNEXPECTED: i32 = 0x8000_FFFFu32 as i32; // returned when the bin is already empty
    com_ready();
    // SAFETY: documented Win32 call; null root = every drive, no window handle needed.
    let hr = unsafe { SHEmptyRecycleBinW(0, std::ptr::null(), SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND) };
    hr >= 0 || hr == E_UNEXPECTED
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set_age(p: &Path, age: Duration) {
        let f = fs::File::options().write(true).open(p).unwrap();
        f.set_modified(SystemTime::now() - age).unwrap();
    }

    #[test]
    fn clean_dir_removes_only_old_files_inside_the_folder() {
        let root = std::env::temp_dir().join(format!("kerno-clean-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let dir = root.join("target");
        let outside = root.join("outside.txt");
        fs::create_dir_all(dir.join("old_sub")).unwrap();
        fs::write(&outside, b"keep me").unwrap();
        fs::write(dir.join("old.tmp"), b"12345").unwrap();
        fs::write(dir.join("new.tmp"), b"abc").unwrap();
        fs::write(dir.join("old_sub").join("deep.tmp"), b"xy").unwrap();
        let day2 = Duration::from_secs(2 * 86400);
        set_age(&dir.join("old.tmp"), day2);
        set_age(&dir.join("old_sub").join("deep.tmp"), day2);
        set_age(&outside, day2);

        assert_eq!(usage(&dir), Usage { bytes: 10, files: 3 });
        let c = clean_dir(&dir, MIN_AGE);
        assert_eq!((c.removed, c.freed, c.kept, c.skipped), (2, 7, 1, 0));
        assert!(!dir.join("old.tmp").exists());
        assert!(dir.join("new.tmp").exists(), "recent files are kept");
        assert!(dir.exists(), "the folder itself is never removed");
        assert!(outside.exists(), "nothing outside the folder is touched");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn missing_folder_is_a_no_op() {
        let p = Path::new(r"C:\definitely\not\here\kerno");
        assert_eq!(usage(p), Usage::default());
        assert_eq!(clean_dir(p, MIN_AGE), Cleaned::default());
    }
}
