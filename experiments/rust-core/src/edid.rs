//! Classification of explicitly selected saved EDID files, never live identity.
//!
//! Registry IDs mirror redmi_monitor/gpro_identity.py (GProCopilot v1.0.6,
//! upstream 6786a876f9ee5fbd31fbb037bb026ab93da6ca9d, MIT;
//! see docs/GPROCOPILOT_IDENTITY_LICENSE.txt).
use std::{
    ffi::OsStr, fs, io::{self, Read}, path::Path,
};

const BLOCK: usize = 128;
const MAX_EDID: usize = 256 * BLOCK;
const HEADER: [u8; 8] = [0, 255, 255, 255, 255, 255, 255, 0];
const INVALID_EDID: &str = "saved binary EDID has invalid header, block count or checksum";
const INVALID_VENDOR: &str = "saved EDID does not contain a valid vendor/product identifier";
const INVALID_FILE: &str = "expected a bounded regular file";
pub const CLASSIFICATION_FAILURE: &str = "Could not classify the selected binary EDID.";

#[derive(Debug, PartialEq, Eq)]
pub struct Classification {
    identifier: String,
    model: Option<&'static str>,
    qualification: &'static str,
}

impl Classification {
    /// The only interpolated values are validated ASCII identifiers or fixed registry strings.
    pub fn to_json(&self) -> String {
        let model = self.model.map_or("null".into(), |name| format!("\"{name}\""));
        format!(
            "{{\"edid_identifier\": \"{}\", \"firmware_verified\": false, \"input\": \"saved_binary_edid\", \"live_identity_verified\": false, \"qualification\": \"{}\", \"registry_model\": {}, \"write_compatibility_verified\": false}}",
            self.identifier, self.qualification, model
        )
    }
}

pub fn classify(raw: &[u8]) -> Result<Classification, &'static str> {
    if !(BLOCK..=MAX_EDID).contains(&raw.len())
        || !raw.starts_with(&HEADER)
        || raw.len() != (1 + usize::from(raw[126])) * BLOCK
        || raw.chunks_exact(BLOCK).any(|block| {
            block.iter().copied().fold(0_u8, u8::wrapping_add) != 0
        })
    {
        return Err(INVALID_EDID);
    }
    let pnp = u16::from_be_bytes([raw[8], raw[9]]);
    let mut identifier = String::with_capacity(7);
    for shift in [10, 5, 0] {
        let code = ((pnp >> shift) & 31) as u8;
        if !(1..=26).contains(&code) {
            return Err(INVALID_VENDOR);
        }
        identifier.push(char::from(b'@' + code));
    }
    let product = u16::from_le_bytes([raw[10], raw[11]]);
    use std::fmt::Write as _;
    write!(&mut identifier, "{product:04X}").expect("formatting a String cannot fail");
    let (model, qualification) = match identifier.as_str() {
        "XMI3009" => (Some("G Pro 27U 2026"), "reference_model_only"),
        "XMI27B3" => (Some("G Pro 27U"), "older_model_read_only"),
        _ => (None, "unrecognized"),
    };
    Ok(Classification { identifier, model, qualification })
}

pub fn is_explicit_local_path(path: &OsStr) -> bool {
    let path = path.to_string_lossy();
    // Reject URL, UNC and Windows device namespace syntax on every platform.
    !path.contains("://")
        && !path.as_bytes().get(..2).is_some_and(|prefix| {
            prefix.iter().all(|&b| b == b'/' || b == b'\\')
        })
}

fn bounded_regular(info: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Include non-symlink reparse points, not just ordinary symlinks.
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return false;
        }
    }
    info.is_file() && (BLOCK as u64..=MAX_EDID as u64).contains(&info.len())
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
    Err(io::Error::new(io::ErrorKind::Unsupported, "safe EDID file open is unavailable"))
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

pub fn read_saved(path: &Path) -> io::Result<Vec<u8>> {
    if !is_explicit_local_path(path.as_os_str()) {
        return Err(invalid_file());
    }
    let before = fs::symlink_metadata(path)?;
    if !bounded_regular(&before) {
        return Err(invalid_file());
    }

    let mut file = guarded_open(path)?;
    let opened = file.metadata()?;
    if !bounded_regular(&opened)
        || before.len() != opened.len() || before.modified()? != opened.modified()?
    {
        return Err(invalid_file());
    }
    #[cfg(unix)]
    if !same_inode(&before, &opened) {
        return Err(invalid_file());
    }

    let mut raw = Vec::with_capacity(opened.len() as usize);
    (&mut file).take((MAX_EDID + 1) as u64).read_to_end(&mut raw)?;
    let after = file.metadata()?;
    let latest = fs::symlink_metadata(path)?;
    if !bounded_regular(&latest) || raw.len() as u64 != opened.len()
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
        if !bounded_regular(&latest_file.metadata()?)
            || file_identity(&file)? != file_identity(&latest_file)?
        {
            return Err(invalid_file());
        }
    }
    Ok(raw)
}
