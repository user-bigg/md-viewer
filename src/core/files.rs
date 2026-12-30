use std::{
    ffi::CString,
    fs::{self, File, OpenOptions},
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, Read, Seek, Write},
    os::{
        fd::AsRawFd,
        unix::{
            ffi::OsStrExt,
            fs::{MetadataExt, OpenOptionsExt},
        },
    },
    path::{Path, PathBuf},
    process,
    sync::atomic::{AtomicU32, Ordering},
    time::SystemTime,
};

const MAX_BYTES: u64 = 256 << 20;
const MAX_DAMAGED_BYTES: u64 = 1 << 20;

pub fn fingerprint(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

pub fn open(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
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
    Ok(file)
}

pub fn read_bytes(path: &Path) -> io::Result<Vec<u8>> {
    let mut file = open(path)?;
    let mut bytes = Vec::with_capacity(file.metadata()?.len() as usize);
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

pub fn read(path: &Path) -> io::Result<String> {
    let bytes = read_bytes(path)?;
    String::from_utf8(bytes).map_err(|_| io::Error::other("the text is not in UTF-8"))
}

pub fn read_damaged(path: &Path) -> io::Result<String> {
    let metadata = fs::metadata(path)?;
    if !metadata.is_file() || metadata.len() > MAX_DAMAGED_BYTES {
        return Err(io::Error::other("it cannot be read"));
    }
    Ok(String::from_utf8_lossy(&fs::read(path)?).into_owned())
}

pub fn write(path: &Path, text: &str) -> io::Result<()> {
    let path = match path.canonicalize() {
        Ok(path) => path,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return create(path, text),
        Err(error) => return Err(error),
    };
    let original = OpenOptions::new().read(true).write(true).open(&path)?;
    if original.metadata()?.nlink() > 1 {
        return overwrite(original, text);
    }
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
    let result = file.write_all(text.as_bytes()).and_then(|()| file.sync_all());
    if result.is_err() {
        let _ = fs::remove_file(path);
    }
    result
}

fn overwrite(mut file: File, text: &str) -> io::Result<()> {
    let mut old = Vec::new();
    file.read_to_end(&mut old)?;
    let result = replace(&mut file, text.as_bytes());
    if result.is_err() {
        let _ = replace(&mut file, &old);
    }
    result
}

fn replace(file: &mut File, bytes: &[u8]) -> io::Result<()> {
    file.rewind()?;
    file.write_all(bytes)?;
    file.set_len(bytes.len() as u64)?;
    file.sync_all()
}

fn temporary_file(path: &Path) -> io::Result<(PathBuf, File)> {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let number = COUNTER.fetch_add(1, Ordering::Relaxed);
    let temporary = path.with_file_name(format!(".mdv-{}-{number}.tmp", process::id()));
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

pub fn real_path(path: &Path) -> PathBuf {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return path;
    };
    let Ok(folder) = folder.canonicalize() else {
        return path;
    };
    let on_disk = path.canonicalize().ok().filter(|_| !path.is_symlink());
    folder.join(on_disk.as_ref().and_then(|path| path.file_name()).unwrap_or(name))
}

pub fn same_file(a: &Path, b: &Path) -> bool {
    let resolve = |path: &Path| path.canonicalize().unwrap_or_else(|_| real_path(path));
    resolve(a) == resolve(b)
}

pub(super) fn c_path(path: &Path) -> Option<CString> {
    CString::new(path.as_os_str().as_bytes()).ok()
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{PermissionsExt, symlink};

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

        let twin = folder.join("twin.md");
        fs::hard_link(&path, &twin).unwrap();
        write(&path, "a").unwrap();
        assert_eq!(fs::read_to_string(&twin).unwrap(), "a");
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
    fn replaces_the_file_at_once_and_keeps_its_tags() {
        let folder = folder("atomic");
        let path = folder.join("a.md");
        fs::write(&path, "old text").unwrap();
        let xattr = |arguments: &[&str]| {
            let command = process::Command::new("/usr/bin/xattr")
                .args(arguments)
                .arg(&path)
                .output();
            String::from_utf8(command.unwrap().stdout).unwrap()
        };
        xattr(&["-w", "com.example.tag", "red"]);
        let mut reader = File::open(&path).unwrap();
        write(&path, "new").unwrap();
        let mut seen = String::new();
        reader.read_to_string(&mut seen).unwrap();
        assert_eq!(seen, "old text", "a program reading the file sees it whole");
        assert_eq!(xattr(&["-p", "com.example.tag"]).trim(), "red");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn saves_under_the_longest_name() {
        let folder = folder("long");
        let path = folder.join(format!("{}.md", "я".repeat(252)));
        fs::write(&path, "old").unwrap();
        write(&path, "new").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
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

    #[test]
    fn does_not_wait_for_a_pipe() {
        let folder = folder("pipe");
        let path = folder.join("a.md");
        let status = process::Command::new("/usr/bin/mkfifo").arg(&path).status();
        assert!(status.unwrap().success());
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || sender.send(read(&path).is_err()));
        let refused = receiver.recv_timeout(std::time::Duration::from_secs(10));
        assert_eq!(refused, Ok(true));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_full_disk_leaves_the_old_text() {
        const FOLDER: &str = "MDV_FULL_DISK";
        let new = "new text ".repeat(1_000);
        if let Some(folder) = std::env::var_os(FOLDER).map(PathBuf::from) {
            for name in ["alone.md", "linked.md"] {
                assert!(write(&folder.join(name), &new).is_err(), "{name}");
            }
            return;
        }
        let folder = folder("full");
        for name in ["alone.md", "linked.md"] {
            fs::write(folder.join(name), "old text").unwrap();
        }
        fs::hard_link(folder.join("linked.md"), folder.join("twin.md")).unwrap();
        let limited = "trap '' XFSZ; ulimit -f 4; exec \"$0\" --exact \"$1\"";
        let output = process::Command::new("/bin/sh")
            .args(["-c", limited])
            .arg(std::env::current_exe().unwrap())
            .arg("core::files::tests::a_full_disk_leaves_the_old_text")
            .env(FOLDER, &folder)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success() && said.contains("1 passed"), "{said}");
        for name in ["alone.md", "linked.md"] {
            assert_eq!(
                fs::read_to_string(folder.join(name)).unwrap(),
                "old text",
                "{name}"
            );
        }
        let left = fs::read_dir(&folder).unwrap().count();
        assert_eq!(left, 3, "no temporary files stay behind");
        fs::remove_dir_all(folder).unwrap();
    }
}
