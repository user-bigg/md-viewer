use std::{
    ffi::CString,
    fs::{self, File, OpenOptions},
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, Read, Write},
    os::{
        fd::AsRawFd,
        unix::{ffi::OsStrExt, fs::OpenOptionsExt},
    },
    path::{Path, PathBuf},
    process,
    sync::atomic::{AtomicU32, Ordering},
    time::SystemTime,
};

const MAX_BYTES: u64 = 256 << 20;

pub fn fingerprint(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

pub fn read(path: &Path) -> io::Result<String> {
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)?;
    let metadata = file.metadata()?;
    if metadata.is_dir() {
        return Err(io::Error::other("it is a folder"));
    }
    if !metadata.is_file() {
        return Err(io::Error::other("it is not a regular file"));
    }
    if metadata.len() > MAX_BYTES {
        return Err(io::Error::other("the file is larger than 256 MB"));
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.read_to_end(&mut bytes)?;
    String::from_utf8(bytes).map_err(|_| io::Error::other("the text is not in UTF-8"))
}

pub fn write(path: &Path, text: &str) -> io::Result<()> {
    let path = match path.canonicalize() {
        Ok(path) => path,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return create(path, text),
        Err(error) => return Err(error),
    };
    let original = OpenOptions::new().write(true).open(&path)?;
    let (temporary, mut file) = match temporary_file(&path) {
        Ok(created) => created,
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            return overwrite(original, text);
        }
        Err(error) => return Err(error),
    };
    let result = file
        .write_all(text.as_bytes())
        .and_then(|()| copy_metadata(&path, &file))
        .and_then(|()| file.set_modified(SystemTime::now()))
        .and_then(|()| file.sync_all())
        .and_then(|()| fs::rename(&temporary, &path));
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn create(path: &Path, text: &str) -> io::Result<()> {
    let mut file = File::create_new(path)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()
}

fn overwrite(mut file: File, text: &str) -> io::Result<()> {
    file.write_all(text.as_bytes())?;
    file.set_len(text.len() as u64)?;
    file.sync_all()
}

fn temporary_file(path: &Path) -> io::Result<(PathBuf, File)> {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let number = COUNTER.fetch_add(1, Ordering::Relaxed);
    let temporary = path.with_file_name(format!(".{name}.{}-{number}.tmp", process::id()));
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temporary)?;
    Ok((temporary, file))
}

fn copy_metadata(from: &Path, to: &File) -> io::Result<()> {
    let from = File::open(from)?;
    let state = std::ptr::null_mut();
    let flags = libc::COPYFILE_METADATA;
    match unsafe { libc::fcopyfile(from.as_raw_fd(), to.as_raw_fd(), state, flags) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

pub fn same_file(a: &Path, b: &Path) -> bool {
    let resolve = |path: &Path| path.canonicalize().or_else(|_| std::path::absolute(path));
    matches!((resolve(a), resolve(b)), (Ok(a), Ok(b)) if a == b)
}

pub(super) fn c_path(path: &Path) -> Option<CString> {
    CString::new(path.as_os_str().as_bytes()).ok()
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};

    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("mdv-files-{}-{name}", process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn saves_exact_bytes_and_leaves_no_traces() {
        let folder = folder("bytes");
        let path = folder.join("a b.md");
        for text in ["\u{feff}# a\r\n\0\u{2028}", "", "мир"] {
            write(&path, text).unwrap();
            assert_eq!(read(&path).unwrap(), text);
            assert_eq!(fs::read(&path).unwrap(), text.as_bytes());
        }
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn keeps_permissions_and_links() {
        let folder = folder("links");
        let (path, link) = (folder.join("real.md"), folder.join("link.md"));
        fs::write(&path, "old").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
        symlink("real.md", &link).unwrap();
        let old = SystemTime::now() - std::time::Duration::from_secs(3_600);
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(old)
            .unwrap();
        write(&link, "new").unwrap();
        let modified = fs::metadata(&path).unwrap().modified().unwrap();
        assert!(
            modified > old + std::time::Duration::from_secs(60),
            "other programs see the change"
        );
        assert!(link.is_symlink());
        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o640);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn respects_protection() {
        let folder = folder("locked");
        let path = folder.join("a.md");
        fs::write(&path, "old text").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
        assert!(write(&path, "new").is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "old text");

        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o555)).unwrap();
        write(&path, "new").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn explains_what_it_cannot_read() {
        let folder = folder("bad");
        let path = folder.join("a.md");
        fs::write(&path, [0xFF, 0xFE, 0x41]).unwrap();
        assert!(read(&path).unwrap_err().to_string().contains("UTF-8"));
        assert!(read(&folder).unwrap_err().to_string().contains("folder"));
        assert!(read(Path::new("/dev/null")).is_err());
        fs::remove_dir_all(folder).unwrap();
    }
}
