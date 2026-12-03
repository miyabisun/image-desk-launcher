//! How much room is left on the drive of a folder.

use std::path::Path;

/// The bytes this user can still write on the drive `path` lies on, or would lie on: the
/// nearest folder of it that is there is asked.
///
/// # Errors
///
/// Tells, with the folder asked, why the system could not tell.
pub fn free(path: &Path) -> Result<u64, String> {
    let there = path
        .ancestors()
        .find(|folder| folder.is_dir())
        .ok_or_else(|| format!("{}: no folder of it is there", path.display()))?;
    free_at(there).map_err(|error| format!("{}: {error}", there.display()))
}

#[cfg(unix)]
fn free_at(folder: &Path) -> std::io::Result<u64> {
    use std::os::unix::ffi::OsStrExt as _;

    let name = std::ffi::CString::new(folder.as_os_str().as_bytes())?;
    let mut stat = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: `name` is a NUL-terminated path and `stat` is space for the one record statvfs
    // writes, which is read only once it says it wrote it.
    let stat = unsafe {
        if libc::statvfs(name.as_ptr(), stat.as_mut_ptr()) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        stat.assume_init()
    };
    // the blocks free to those who are not the superuser, of the fragment size
    Ok(stat.f_bavail.saturating_mul(stat.f_frsize))
}

#[cfg(windows)]
fn free_at(folder: &Path) -> std::io::Result<u64> {
    use std::os::windows::ffi::OsStrExt as _;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    let name: Vec<u16> = folder
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut available = 0_u64;
    // SAFETY: `name` is a NUL-terminated wide path, and the one count asked for is written into
    // `available`; the others are not asked for.
    let done = unsafe {
        GetDiskFreeSpaceExW(
            name.as_ptr(),
            &raw mut available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if done == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(available)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_not_made_yet_is_told_the_room_of_the_drive_it_would_lie_on() {
        let dir = tempfile::tempdir().unwrap();
        let there = free(dir.path()).unwrap();
        assert!(there > 0, "{there}");
        let later = free(&dir.path().join("models").join("vae")).unwrap();
        // the same drive, give or take what others write meanwhile
        assert!(later.abs_diff(there) < 1 << 30, "{there} {later}");
    }
}
