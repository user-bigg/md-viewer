use std::{
    fs, io,
    path::{Path, PathBuf},
};

use super::{
    formats,
    search::{Found, Kind},
    workspace::{compare_names, is_markdown},
};

const MOST_ENTRIES: usize = 200;
const MOST_READ: usize = 20_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wanted {
    Files,
    Folders,
}

pub fn is_path(query: &str) -> bool {
    let query = query.trim_start();
    query == "~"
        || ["/", "~/", "./", "../"]
            .iter()
            .any(|start| query.starts_with(start))
}

pub fn expanded(query: &str, home: &Path, base: &Path) -> PathBuf {
    let query = query.trim_start();
    if query == "~" {
        return home.to_owned();
    }
    match query.strip_prefix("~/") {
        Some(rest) => home.join(rest.trim_start_matches('/')),
        None => base.join(query),
    }
}

pub fn shortened(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

pub fn split(query: &str) -> (&str, &str) {
    let query = query.trim_start();
    if query == "~" {
        return (query, "");
    }
    query.split_at(query.rfind('/').map_or(0, |index| index + 1))
}

pub fn with_slash(folder: &str) -> String {
    match folder.is_empty() || folder.ends_with('/') {
        true => folder.to_owned(),
        false => format!("{folder}/"),
    }
}

pub fn matching(
    query: &str,
    home: &Path,
    base: &Path,
    wanted: Wanted,
    decompose: fn(&str) -> String,
) -> Vec<Found> {
    let plain = |name: &str| match name.is_ascii() {
        true => name.to_owned(),
        false => decompose(name),
    };
    let (typed, start) = split(query);
    let folder = expanded(typed, home, base);
    let exact = plain(start);
    let lower = exact.to_lowercase();
    let place = with_slash(&shortened(&folder, home));
    let Ok(entries) = fs::read_dir(&folder) else {
        return Vec::new();
    };
    let mut found: Vec<Found> = entries
        .take(MOST_READ)
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let name = entry.file_name().to_str()?.to_owned();
            let known = plain(&name);
            let is_hidden = name.starts_with('.') && !start.starts_with('.');
            if is_hidden || !known.to_lowercase().starts_with(&lower) {
                return None;
            }
            let path = folder.join(&name);
            let is_folder = match entry.file_type() {
                Ok(kind) if kind.is_symlink() => path.is_dir(),
                kind => kind.is_ok_and(|kind| kind.is_dir()),
            };
            let is_shown = match wanted {
                Wanted::Files => is_folder || is_markdown(&name) || known == exact,
                Wanted::Folders => is_folder,
            };
            let kind = if is_folder { Kind::Folder } else { Kind::File };
            is_shown.then(|| Found::named(format!("{place}{name}"), path, kind))
        })
        .collect();
    let is_exact = |found: &Found| {
        found
            .path
            .file_name()
            .is_some_and(|name| name.to_str().is_some_and(|name| plain(name) == exact))
    };
    found.sort_by(|a, b| {
        is_exact(b)
            .cmp(&is_exact(a))
            .then((a.kind == Kind::Folder).cmp(&(b.kind == Kind::Folder)))
            .then_with(|| compare_names(&a.file, &b.file))
    });
    found.truncate(MOST_ENTRIES);
    let is_new = wanted == Wanted::Files && is_markdown(start) && !start.starts_with('.');
    if is_new && folder.is_dir() && !folder.join(start).exists() {
        let path = folder.join(start);
        found.push(Found::named(format!("{place}{start}"), path, Kind::New));
    }
    found
}

pub fn with_extension(name: &str, usual: &str) -> String {
    let path = Path::new(name);
    let own = path.extension().unwrap_or_default().to_string_lossy();
    let is_known = is_markdown(name) || formats::is_text_name(path) || formats::is_picture_name(path);
    let has_own = !own.is_empty() && (is_known || own.eq_ignore_ascii_case(usual));
    match has_own || usual.is_empty() {
        true => name.to_owned(),
        false => format!("{}.{usual}", name.trim_end_matches('.')),
    }
}

pub fn renamed(path: &Path, name: &str) -> Result<PathBuf, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Type a name".to_owned());
    }
    if name.contains(['/', '\0']) {
        return Err("A name cannot contain “/”".to_owned());
    }
    let is_hidden = path
        .file_name()
        .is_some_and(|name| name.to_string_lossy().starts_with('.'));
    if name.starts_with('.') && !is_hidden {
        return Err("A name that starts with a dot would hide the file".to_owned());
    }
    let usual = path.extension().unwrap_or_default().to_string_lossy();
    let name = with_extension(name, &usual);
    let new = path.with_file_name(&name);
    if new != path && is_taken(path, &new) {
        return Err(format!("“{name}” already exists"));
    }
    Ok(new)
}

fn is_taken(old: &Path, new: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Ok(there) = fs::symlink_metadata(new) else {
        return false;
    };
    let is_same = fs::symlink_metadata(old)
        .is_ok_and(|own| (own.dev(), own.ino()) == (there.dev(), there.ino()) && own.nlink() == 1);
    !is_same
}

pub fn rename(old: &Path, new: &Path) -> io::Result<()> {
    if old == new {
        return Ok(());
    }
    let is_only_spelling = new.exists() && !is_taken(old, new);
    if is_only_spelling {
        return fs::rename(old, new);
    }
    let (Some(from), Some(to)) = (super::files::c_path(old), super::files::c_path(new)) else {
        return Err(io::Error::other(
            "the name contains a character that is not allowed",
        ));
    };
    let flags = libc::RENAME_EXCL;
    if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), flags) } == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    let is_unsupported = matches!(error.raw_os_error(), Some(libc::ENOTSUP | libc::EINVAL));
    if !is_unsupported {
        return Err(error);
    }
    if fs::symlink_metadata(new).is_ok() {
        return Err(io::Error::from_raw_os_error(libc::EEXIST));
    }
    fs::rename(old, new)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("mdv-paths-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder.canonicalize().unwrap()
    }

    #[test]
    fn tells_paths_from_names() {
        for path in ["/", "~", "~/a", "./a", "../a", " /tmp"] {
            assert!(is_path(path), "{path}");
        }
        for name in ["", "a", "a/b", "~a", ".a", "..."] {
            assert!(!is_path(name), "{name}");
        }
    }

    #[test]
    fn expands_and_shortens() {
        let (home, base) = (Path::new("/Users/me"), Path::new("/work"));
        for (query, path) in [
            ("~", "/Users/me"),
            ("~/a b/c.md", "/Users/me/a b/c.md"),
            ("~//etc", "/Users/me/etc"),
            ("/etc/x", "/etc/x"),
            ("./x", "/work/./x"),
            ("x.md", "/work/x.md"),
        ] {
            assert_eq!(expanded(query, home, base), Path::new(path), "{query}");
        }
        assert_eq!(shortened(Path::new("/Users/me/a"), home), "~/a");
        assert_eq!(shortened(home, home), "~");
        assert_eq!(shortened(Path::new("/Users/meow"), home), "/Users/meow");
        assert_eq!(split("~/a/b"), ("~/a/", "b"));
        assert_eq!(split("~"), ("~", ""));
        assert_eq!(split("a"), ("", "a"));
    }

    #[test]
    fn lists_what_a_path_may_become() {
        let home = folder("list");
        for name in ["readme.md", "Release.md", "photo.png", ".hidden.md", "мир.md"] {
            fs::write(home.join(name), "").unwrap();
        }
        fs::create_dir(home.join("research")).unwrap();
        let list = |query: &str, wanted| -> Vec<String> {
            let decompose = |name: &str| name.replace('й', "и\u{306}");
            let found = matching(query, &home, &home, wanted, decompose).into_iter();
            found
                .map(|found| match found.kind {
                    Kind::Folder => format!("{}/", found.file),
                    Kind::New => format!("+{}", found.file),
                    _ => found.file,
                })
                .collect()
        };
        assert_eq!(
            list("~/re", Wanted::Files),
            ["~/readme.md", "~/Release.md", "~/research/"]
        );
        assert_eq!(list("~/RE", Wanted::Folders), ["~/research/"]);
        assert_eq!(list("~", Wanted::Folders), ["~/research/"]);
        assert_eq!(list("~/М", Wanted::Files), ["~/мир.md"]);
        assert_eq!(list("~/photo", Wanted::Files), Vec::<String>::new());
        assert_eq!(
            list("~/photo.png", Wanted::Files),
            ["~/photo.png"],
            "asked for by its name"
        );
        assert_eq!(list("~/.h", Wanted::Files), ["~/.hidden.md"]);
        assert_eq!(list("~/new.md", Wanted::Files), ["+~/new.md"]);
        fs::write(home.join("и\u{306}.png"), "").unwrap();
        assert_eq!(
            list("~/й.png", Wanted::Files),
            ["~/и\u{306}.png"],
            "either spelling"
        );
        assert_eq!(list("~/none/new.md", Wanted::Files), Vec::<String>::new());
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn renames_without_replacing() {
        let folder = folder("rename");
        let (old, taken) = (folder.join("old.md"), folder.join("taken.md"));
        fs::write(&old, "old").unwrap();
        fs::write(&taken, "taken").unwrap();
        assert_eq!(renamed(&old, " new "), Ok(folder.join("new.md")));
        assert_eq!(renamed(&old, "new.txt"), Ok(folder.join("new.txt")));
        assert_eq!(renamed(&old, "old"), Ok(old.clone()));
        for name in ["Version 1.2", "Meeting 31.12", "Mr. Smith"] {
            assert_eq!(renamed(&old, name), Ok(folder.join(format!("{name}.md"))));
        }
        assert_eq!(renamed(&folder.join("a.zip"), "b"), Ok(folder.join("b.zip")));
        for name in ["", " ", "a/b", ".new", "taken", "taken.md"] {
            assert!(renamed(&old, name).is_err(), "{name:?}");
        }
        assert!(rename(&old, &taken).is_err());
        assert_eq!(fs::read_to_string(&taken).unwrap(), "taken");

        let other_case = renamed(&old, "Old").unwrap();
        rename(&old, &other_case).unwrap();
        let names: Vec<_> = fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert!(names.contains(&"Old.md".into()) && names.len() == 2, "{names:?}");

        let new = folder.join("new.md");
        rename(&other_case, &new).unwrap();
        assert_eq!(fs::read_to_string(&new).unwrap(), "old");
        fs::remove_dir_all(folder).unwrap();
    }
}
