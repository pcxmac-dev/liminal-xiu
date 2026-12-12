//! Shared by session URLs, OSC 7 and the PTY host. Refuse unsupported
//! platforms and kernels instead of falling back to a path-only check.

use super::Refusal;
use std::fs::File;
use std::path::{Component, Path, PathBuf};

/// An opened object in the session tree. A later broker must use the handle
/// (for example, fchdir on Linux). A pathname alone can be swapped on disk.
#[derive(Debug)]
pub struct Confined {
    path: PathBuf,
    handle: File,
    directory: bool,
}

impl Confined {
    /// Display only. Do not reopen by name.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Metadata handle, without read or write access.
    pub fn handle(&self) -> &File {
        &self.handle
    }

    pub fn is_dir(&self) -> bool {
        self.directory
    }
}

/// Accept an existing file or directory at or beneath an absolute trusted
/// root. Relative names are rooted here, never in the process's cwd.
pub fn confine(root: &Path, path: &Path) -> Result<Confined, Refusal> {
    #[cfg(windows)]
    let (root, path) = (local_name(root)?, local_name(path)?);
    if !root.is_absolute()
        || path.as_os_str().is_empty()
        || root
            .components()
            .chain(path.components())
            .any(|c| c == Component::ParentDir)
    {
        return Err(Refusal::Path);
    }
    let path = root.join(path);
    if !path.starts_with(root) {
        return Err(Refusal::Path);
    }
    let handle = open(root, &path).map_err(|_| Refusal::Path)?;
    let meta = handle.metadata().map_err(|_| Refusal::Path)?;
    if !meta.is_dir() && !meta.is_file() {
        return Err(Refusal::Path);
    }
    Ok(Confined {
        path,
        handle,
        directory: meta.is_dir(),
    })
}

/// Match ordinary absolute paths against a root supplied by canonicalize().
/// Reject device, UNC, drive-relative and root-relative paths before joining.
#[cfg(windows)]
fn local_name(path: &Path) -> Result<&Path, Refusal> {
    use std::path::Prefix;
    match path.components().next() {
        Some(Component::Prefix(p)) => match p.kind() {
            Prefix::Disk(_) if path.is_absolute() => Ok(path),
            Prefix::VerbatimDisk(_) if path.is_absolute() => path
                .to_str()
                .and_then(|name| name.strip_prefix(r"\\?\"))
                .filter(|name| !name.contains('/'))
                .map(Path::new)
                .ok_or(Refusal::Path),
            _ => Err(Refusal::Path),
        },
        Some(Component::RootDir) => Err(Refusal::Path),
        _ => Ok(path),
    }
}

#[cfg(target_os = "linux")]
fn open(root: &Path, path: &Path) -> std::io::Result<File> {
    use rustix::fs::{CWD, Mode, OFlags, ResolveFlags, openat2};
    let flags = OFlags::CLOEXEC | OFlags::PATH;
    let dir = openat2(
        CWD,
        root,
        flags | OFlags::DIRECTORY,
        Mode::empty(),
        ResolveFlags::NO_SYMLINKS,
    )?;
    let relative = path
        .strip_prefix(root)
        .map_err(|_| std::io::ErrorKind::InvalidInput)?;
    let name = if relative.as_os_str().is_empty() {
        Path::new(".")
    } else {
        relative
    };
    Ok(openat2(
        dir,
        name,
        flags,
        Mode::empty(),
        ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS,
    )?
    .into())
}

#[cfg(windows)]
fn open(root: &Path, path: &Path) -> std::io::Result<File> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use std::path::Prefix;
    use windows_sys::Win32::{
        Storage::FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ, GetDriveTypeW,
        },
        System::WindowsProgramming::{DRIVE_CDROM, DRIVE_FIXED, DRIVE_RAMDISK, DRIVE_REMOVABLE},
    };
    let denied = std::io::ErrorKind::PermissionDenied;
    let Some(Component::Prefix(prefix)) = root.components().next() else {
        return Err(denied.into());
    };
    let Prefix::Disk(letter) = prefix.kind() else {
        return Err(denied.into());
    };
    let drive = [letter as u16, b':' as u16, b'\\' as u16, 0];
    // SAFETY: a NUL-terminated drive root with storage live for this call.
    let kind = unsafe { GetDriveTypeW(drive.as_ptr()) };
    if !matches!(
        kind,
        DRIVE_FIXED | DRIVE_REMOVABLE | DRIVE_CDROM | DRIVE_RAMDISK
    ) {
        return Err(denied.into());
    }
    // Reject alternate streams, device names and components Win32 can trim.
    for component in path.components() {
        if let Component::Normal(name) = component {
            let name = name.to_str().ok_or(denied)?;
            let stem = name
                .split('.')
                .next()
                .unwrap_or_default()
                .trim_end()
                .to_ascii_uppercase();
            if name.contains([':', '\\', '/', '\0'])
                || name.ends_with([' ', '.'])
                || matches!(
                    stem.as_str(),
                    "NUL" | "CON" | "CONIN$" | "CONOUT$" | "AUX" | "PRN"
                )
                || stem
                    .strip_prefix("COM")
                    .or_else(|| stem.strip_prefix("LPT"))
                    .is_some_and(|n| n.chars().count() == 1 && "0123456789¹²³".contains(n))
            {
                return Err(denied.into());
            }
        }
    }
    // Walk from the trusted session root down. Open each reparse point
    // itself and reject it before looking at its children. Hold the ancestors
    // without sharing writes or deletes while checking the canonical prefix.
    let mut ancestors: Vec<_> = path
        .ancestors()
        .take_while(|p| p.starts_with(root))
        .collect();
    ancestors.reverse();
    let mut held = Vec::new();
    for part in ancestors {
        let handle = File::options()
            .access_mode(FILE_READ_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .share_mode(FILE_SHARE_READ)
            .open(part)?;
        check_attributes(handle.metadata()?.file_attributes())?;
        held.push(handle);
    }
    let canonical_root = root.canonicalize()?;
    if !canonical_root.is_dir() || !path.canonicalize()?.starts_with(&canonical_root) {
        return Err(denied.into());
    }
    held.pop().ok_or_else(|| denied.into())
}

#[cfg(windows)]
fn check_attributes(attributes: u32) -> std::io::Result<()> {
    use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
    if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
    Ok(())
}

#[cfg(not(any(windows, target_os = "linux")))]
fn open(_: &Path, _: &Path) -> std::io::Result<File> {
    Err(std::io::ErrorKind::Unsupported.into())
}

#[test]
#[cfg(windows)]
fn windows_refuses_every_reparse_tag() {
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
    };
    assert!(check_attributes(FILE_ATTRIBUTE_DIRECTORY).is_ok());
    assert!(check_attributes(FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY).is_err());
    assert!(check_attributes(FILE_ATTRIBUTE_REPARSE_POINT).is_err());
}
