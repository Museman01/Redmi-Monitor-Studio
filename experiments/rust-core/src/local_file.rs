//! Bounded handling of explicitly selected local files.
use std::{
    ffi::OsStr, fs,
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
};

const INVALID_FILE: &str = "expected a bounded regular file";

pub fn is_explicit_local_path(path: &OsStr) -> bool {
    let path = path.to_string_lossy();
    // Reject URL, UNC and Windows device namespace syntax on every platform.
    !path.contains("://")
        && !path.as_bytes().get(..2).is_some_and(|prefix| {
            prefix.iter().all(|&b| b == b'/' || b == b'\\')
        })
}

fn regular(info: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Include non-symlink reparse points, not just ordinary symlinks.
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return false;
        }
    }
    info.is_file()
}

fn bounded_regular(info: &fs::Metadata, min: usize, max: usize) -> bool {
    regular(info) && (min as u64..=max as u64).contains(&info.len())
}

fn invalid_file() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, INVALID_FILE)
}

#[cfg(unix)]
fn guarded_open(path: &Path) -> io::Result<fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    // A replaced leaf symlink is refused and a replaced FIFO cannot block open.
    fs::OpenOptions::new().read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path)
}

#[cfg(windows)]
fn guarded_open(path: &Path) -> io::Result<fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
    fs::OpenOptions::new().read(true).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(path)
}

#[cfg(not(any(unix, windows)))]
fn guarded_open(_path: &Path) -> io::Result<fs::File> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "safe local file open is unavailable"))
}

#[cfg(unix)]
fn same_inode(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    (a.dev(), a.ino()) == (b.dev(), b.ino())
}

#[cfg(windows)]
fn file_identity(file: &fs::File) -> io::Result<(u32, u32, u32)> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
    };
    let mut info = std::mem::MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
    // The handle belongs to the live File; Windows initializes the struct upon success.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let info = unsafe { info.assume_init() };
    Ok((info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow))
}

/// Read only a selected regular file, using the caller's bounded size range.
/// This does not determine whether an underlying filesystem is network-mounted.
pub fn read_regular(path: &Path, min: usize, max: usize) -> io::Result<Vec<u8>> {
    if min > max || max > 1024 * 1024 || !is_explicit_local_path(path.as_os_str()) {
        return Err(invalid_file());
    }
    let before = fs::symlink_metadata(path)?;
    if !bounded_regular(&before, min, max) {
        return Err(invalid_file());
    }

    let mut file = guarded_open(path)?;
    let opened = file.metadata()?;
    if !bounded_regular(&opened, min, max)
        || before.len() != opened.len() || before.modified()? != opened.modified()?
    {
        return Err(invalid_file());
    }
    #[cfg(unix)]
    if !same_inode(&before, &opened) {
        return Err(invalid_file());
    }

    let mut raw = Vec::with_capacity(opened.len() as usize);
    (&mut file).take((max + 1) as u64).read_to_end(&mut raw)?;
    let after = file.metadata()?;
    let latest = fs::symlink_metadata(path)?;
    if !bounded_regular(&latest, min, max) || raw.len() as u64 != opened.len()
        || after.len() != opened.len() || after.modified()? != opened.modified()?
    {
        return Err(invalid_file());
    }
    #[cfg(unix)]
    if !same_inode(&after, &latest) {
        return Err(invalid_file());
    }
    #[cfg(windows)]
    {
        let latest_file = guarded_open(path)?;
        if !bounded_regular(&latest_file.metadata()?, min, max)
            || file_identity(&file)? != file_identity(&latest_file)?
        {
            return Err(invalid_file());
        }
    }
    Ok(raw)
}

/// Stream a bounded suffix of an explicitly selected regular file, passing
/// whether any leading bytes were skipped to the consumer. The consumer must
/// exhaust the suffix; its result is returned only after file revalidation.
/// No path guard can determine whether the filesystem is network-mounted.
pub fn with_regular_tail<T>(
    path: &Path,
    max: usize,
    consume: impl FnOnce(bool, &mut dyn Read) -> io::Result<T>,
) -> io::Result<T> {
    if !(1..=2 * 1024 * 1024).contains(&max) || !is_explicit_local_path(path.as_os_str()) {
        return Err(invalid_file());
    }
    let before = fs::symlink_metadata(path)?;
    if !regular(&before) {
        return Err(invalid_file());
    }
    let mut file = guarded_open(path)?;
    let opened = file.metadata()?;
    let size = opened.len();
    let modified = opened.modified()?;
    if !regular(&opened) || before.len() != size || before.modified()? != modified {
        return Err(invalid_file());
    }
    #[cfg(unix)]
    if !same_inode(&before, &opened) {
        return Err(invalid_file());
    }

    let skip = size.saturating_sub(max as u64);
    if skip > 0 {
        file.seek(SeekFrom::Start(skip))?;
    }
    let mut suffix = (&mut file).take(size - skip);
    let result = consume(skip > 0, &mut suffix)?;
    if suffix.limit() != 0 {
        return Err(invalid_file());
    }
    let after = file.metadata()?;
    let latest = fs::symlink_metadata(path)?;
    if !regular(&latest) || latest.len() != size || latest.modified()? != modified
        || after.len() != size || after.modified()? != modified
    {
        return Err(invalid_file());
    }
    #[cfg(unix)]
    if !same_inode(&opened, &latest) {
        return Err(invalid_file());
    }
    #[cfg(windows)]
    {
        let latest_file = guarded_open(path)?;
        if !regular(&latest_file.metadata()?) || file_identity(&file)? != file_identity(&latest_file)? {
            return Err(invalid_file());
        }
    }
    Ok(result)
}

/// Check that the destination is an explicit, unused local file name.
pub fn check_new_destination(destination: &Path) -> io::Result<()> {
    if !is_explicit_local_path(destination.as_os_str()) || destination.file_name().is_none() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    #[cfg(windows)]
    if destination.file_name().is_some_and(|name| name.as_encoded_bytes().contains(&b':')) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    match fs::symlink_metadata(destination) {
        Ok(_) => Err(io::ErrorKind::AlreadyExists.into()),
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        Err(_) => Ok(()),
    }
}

/// Publish complete bytes at a new local path, never replacing an existing name.
pub fn write_new(destination: &Path, data: &[u8], max_bytes: usize, draft_prefix: &str) -> io::Result<()> {
    if data.len() > max_bytes {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    check_new_destination(destination)?;
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut draft = tempfile::Builder::new().prefix(draft_prefix).tempfile_in(parent)?;
    draft.write_all(data)?;
    draft.as_file().sync_all()?;
    // Link the complete sibling without replacing an existing name even when
    // another process creates it after the check above. Drop removes the draft.
    fs::hard_link(draft.path(), destination)
}
