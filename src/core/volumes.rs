use std::{
    ffi::{CStr, OsStr},
    fs::Metadata,
    os::{macos::fs::MetadataExt, unix::ffi::OsStrExt},
    path::{Component, Path, PathBuf},
};

const SF_DATALESS: u32 = 0x4000_0000;

pub struct Mount {
    path: PathBuf,
    local: bool,
}

pub fn is_downloaded(metadata: &Metadata) -> bool {
    metadata.st_flags() & SF_DATALESS == 0
}

pub fn local_file(folder: &Path, relative: &str) -> Option<PathBuf> {
    let mounts = mounts();
    let folder = std::path::absolute(folder).ok()?;
    let home = remote_mount(&folder, &mounts);
    let allowed = |path: &Path| {
        let mount = remote_mount(path, &mounts);
        mount.is_none() || mount == home
    };
    let path = normalize(&folder.join(relative));
    if !allowed(&path) {
        return None;
    }
    let path = path.canonicalize().ok().filter(|path| allowed(path))?;
    let metadata = path.metadata().ok()?;
    (metadata.is_file() && is_downloaded(&metadata)).then_some(path)
}

fn normalize(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                result.pop();
            }
            Component::CurDir => {}
            component => result.push(component),
        }
    }
    result
}

fn remote_mount<'a>(path: &Path, mounts: &'a [Mount]) -> Option<&'a Path> {
    mounts
        .iter()
        .filter(|mount| path.starts_with(&mount.path))
        .max_by_key(|mount| mount.path.as_os_str().len())
        .filter(|mount| !mount.local)
        .map(|mount| mount.path.as_path())
}

fn mounts() -> Vec<Mount> {
    let mut list = std::ptr::null_mut();
    let count = unsafe { libc::getmntinfo(&mut list, libc::MNT_NOWAIT) };
    let Ok(count @ 1..) = usize::try_from(count) else {
        return Vec::new();
    };
    unsafe { std::slice::from_raw_parts(list, count) }
        .iter()
        .map(|mount| Mount {
            path: OsStr::from_bytes(unsafe { CStr::from_ptr(mount.f_mntonname.as_ptr()) }.to_bytes()).into(),
            local: mount.f_flags & libc::MNT_LOCAL as u32 != 0,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_network_volumes() {
        let mount = |path: &str, local| Mount {
            path: path.into(),
            local,
        };
        let mounts = [
            mount("/", true),
            mount("/Volumes/share", false),
            mount("/Volumes/disk", true),
        ];
        let remote = |path: &str| remote_mount(Path::new(path), &mounts);
        assert_eq!(remote("/Users/a/b.png"), None);
        assert_eq!(remote("/Volumes/disk/b.png"), None);
        assert_eq!(remote("/Volumes/share/b.png"), Some(Path::new("/Volumes/share")));
        assert_eq!(remote("/Volumes/shared/b.png"), None);
    }

    #[test]
    fn allows_parent_folders_and_rejects_folders() {
        let docs = Path::new("docs");
        assert!(local_file(docs, "assets/earthrise.jpg").is_some());
        assert!(local_file(docs, "../docs/assets/earthrise.jpg").is_some());
        assert_eq!(local_file(docs, "assets"), None);
        assert_eq!(local_file(docs, "assets/missing.png"), None);
        assert_eq!(local_file(docs, "/dev/null"), None);
    }
}
