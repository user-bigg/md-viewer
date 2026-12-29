use std::{
    cmp::Ordering,
    env, fs,
    path::{Path, PathBuf},
    sync::atomic::{self, AtomicBool},
};

const MAX_FILES: usize = 20_000;
const MAX_FOLDERS: usize = 50_000;
pub const EXTENSIONS: [&str; 3] = ["md", "markdown", "mdown"];
const SKIPPED: [&str; 4] = ["node_modules", "bower_components", "__pycache__", "Library"];
const CACHE_MARK: &str = "CACHEDIR.TAG";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listing {
    pub root: PathBuf,
    pub files: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub name: String,
    pub path: String,
    pub children: Vec<Node>,
    pub is_folder: bool,
}

pub fn is_markdown(name: &str) -> bool {
    let extension = name.rsplit_once('.').filter(|(stem, _)| !stem.is_empty());
    extension.is_some_and(|(_, extension)| {
        EXTENSIONS
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
    })
}

pub fn scan(root: &Path, cancel: &AtomicBool) -> Listing {
    let mut files = Vec::new();
    let is_shallow = is_too_broad(root);
    let mut folders = vec![(root.to_owned(), String::new())];
    let mut visited = 0;
    while let Some((folder, prefix)) = folders.pop() {
        visited += 1;
        if cancel.load(atomic::Ordering::Relaxed) || visited > MAX_FOLDERS || files.len() >= MAX_FILES {
            break;
        }
        let Ok(entries) = fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if name.starts_with('.') {
                continue;
            }
            if kind.is_dir() {
                let path = entry.path();
                if !is_shallow && !SKIPPED.contains(&name.as_str()) && !path.join(CACHE_MARK).exists() {
                    folders.push((path, format!("{prefix}{name}/")));
                }
            } else if is_markdown(&name) && (kind.is_file() || entry.path().is_file()) {
                files.push(format!("{prefix}{name}"));
            }
        }
    }
    files.sort_by(|a, b| compare_paths(a, b));
    Listing {
        root: root.to_owned(),
        files,
    }
}

fn is_too_broad(root: &Path) -> bool {
    let home = env::home_dir();
    root.components().count() < 3 || home.is_some_and(|home| home.starts_with(root))
}

fn compare_paths(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.split('/').peekable(), b.split('/').peekable());
    loop {
        match (a.next(), b.next()) {
            (Some(left), Some(right)) => {
                let folders = b.peek().is_some().cmp(&a.peek().is_some());
                let order = if left == right {
                    folders
                } else {
                    folders.then_with(|| compare_names(left, right))
                };
                if order != Ordering::Equal {
                    return order;
                }
            }
            (left, right) => return left.is_some().cmp(&right.is_some()),
        }
    }
}

pub fn compare_names(a: &str, b: &str) -> Ordering {
    let (lower_a, lower_b) = (a.to_lowercase(), b.to_lowercase());
    let (mut left, mut right) = (lower_a.as_str(), lower_b.as_str());
    while let (Some(x), Some(y)) = (left.chars().next(), right.chars().next()) {
        if x.is_ascii_digit() && y.is_ascii_digit() {
            let (number_a, rest_a) = take_number(left);
            let (number_b, rest_b) = take_number(right);
            let order = number_a.len().cmp(&number_b.len()).then(number_a.cmp(number_b));
            if order != Ordering::Equal {
                return order;
            }
            (left, right) = (rest_a, rest_b);
        } else {
            if x != y {
                return x.cmp(&y);
            }
            left = &left[x.len_utf8()..];
            right = &right[y.len_utf8()..];
        }
    }
    left.len().cmp(&right.len()).then_with(|| a.cmp(b))
}

fn take_number(text: &str) -> (&str, &str) {
    let end = text.bytes().take_while(u8::is_ascii_digit).count();
    let (number, rest) = text.split_at(end);
    (number.trim_start_matches('0'), rest)
}

pub fn tree(files: &[String]) -> Vec<Node> {
    let mut roots: Vec<Node> = Vec::new();
    for file in files {
        let mut level = &mut roots;
        let mut end = 0;
        for name in file.split('/') {
            end += name.len();
            let path = &file[..end];
            end += 1;
            if level.last().is_none_or(|node| node.path != path) {
                level.push(Node {
                    name: name.to_owned(),
                    path: path.to_owned(),
                    children: Vec::new(),
                    is_folder: end <= file.len(),
                });
            }
            level = &mut level.last_mut().expect("the node was just added").children;
        }
    }
    roots
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_markdown_and_skips_noise() {
        let root = env::temp_dir().join(format!("mdv-workspace-{}/a/b", std::process::id()));
        for path in [
            "README.md",
            "note 10.md",
            "Note 2.md",
            "image.png",
            ".hidden.md",
            "docs/guide.markdown",
            "docs/api/x.md",
            "empty/a.txt",
            ".git/a.md",
            "node_modules/a/README.md",
            "target/CACHEDIR.TAG",
            "target/doc.md",
            "Абзац.md",
            ".md",
        ] {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
        }
        std::os::unix::fs::symlink(&root, root.join("docs/loop")).unwrap();
        let listing = scan(&root, &AtomicBool::new(false));
        assert_eq!(
            listing.files,
            [
                "docs/api/x.md",
                "docs/guide.markdown",
                "Note 2.md",
                "note 10.md",
                "README.md",
                "Абзац.md"
            ]
        );
        let nodes = tree(&listing.files);
        assert_eq!(nodes.len(), 5);
        assert!(nodes[0].is_folder && nodes[0].children[0].is_folder);
        assert_eq!(nodes[0].children[0].children[0].path, "docs/api/x.md");
        assert!(!nodes[1].is_folder);
        assert!(scan(&root, &AtomicBool::new(true)).files.is_empty());
        fs::remove_dir_all(root.parent().unwrap().parent().unwrap()).unwrap();
    }

    #[test]
    fn never_walks_the_whole_home_folder() {
        assert!(is_too_broad(Path::new("/")));
        assert!(is_too_broad(Path::new("/Users")));
        assert!(is_too_broad(&env::home_dir().unwrap()));
        assert!(!is_too_broad(&env::home_dir().unwrap().join("notes")));
    }
}
