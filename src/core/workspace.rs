use std::{
    cmp::Ordering,
    env, fs,
    path::{Path, PathBuf},
    sync::atomic::{self, AtomicBool},
};

use super::tabs;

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
pub struct Project {
    pub title: String,
    pub listing: Listing,
}

impl Project {
    pub fn files(&self) -> impl Iterator<Item = (String, PathBuf)> {
        let files = self.listing.files.iter();
        files.map(|file| (self.name(file), self.listing.root.join(file)))
    }

    fn name(&self, file: &str) -> String {
        match self.title.is_empty() {
            true => file.to_owned(),
            false => format!("{}/{file}", self.title),
        }
    }
}

pub fn projects(roots: Vec<PathBuf>, known: &[Project]) -> Vec<Project> {
    let labels = tabs::folder_labels(&roots).into_iter();
    let is_alone = roots.len() == 1;
    let names: Vec<String> = roots.iter().map(|root| project_name(root)).collect();
    let titles: Vec<String> = labels
        .zip(&names)
        .map(|(label, name)| {
            let is_unique = names.iter().filter(|other| *other == name).count() == 1;
            match label.folder {
                _ if is_alone => String::new(),
                Some(folder) if !is_unique => format!("{folder}/{}", label.name),
                _ => name.clone(),
            }
        })
        .collect();
    let known_all = known;
    let listing = |root: PathBuf| {
        let mut known = known.iter().map(|project| &project.listing);
        let listing = known.find(|listing| listing.root == root).cloned();
        listing.unwrap_or_else(|| absorbed(root, known_all))
    };
    let pairs = titles.into_iter().zip(roots);
    pairs
        .map(|(title, root)| Project {
            title,
            listing: listing(root),
        })
        .collect()
}

fn project_name(root: &Path) -> String {
    let name = |path: &Path| {
        let name = path.file_name().unwrap_or(path.as_os_str());
        name.to_string_lossy().into_owned()
    };
    let is_repository = |folder: &Path| folder.join(".git").exists();
    let is_inside = !is_repository(root) && root.ancestors().skip(1).any(is_repository);
    match root.parent().filter(|_| is_inside) {
        Some(parent) => format!("{}/{}", name(parent), name(root)),
        None => name(root),
    }
}

fn absorbed(root: PathBuf, known: &[Project]) -> Listing {
    let mut files = Vec::new();
    for listing in known.iter().map(|project| &project.listing) {
        if !is_too_broad(&root)
            && let Ok(inside) = listing.root.strip_prefix(&root)
            && let Some(inside) = inside.to_str()
        {
            files.extend(listing.files.iter().map(|file| format!("{inside}/{file}")));
        }
    }
    files.sort_by(|a, b| compare_paths(a, b));
    Listing { root, files }
}

pub fn roots(known: &[PathBuf], open: &[PathBuf]) -> Vec<PathBuf> {
    let mut roots = grown_roots(known, open);
    roots.retain(|root| open.is_empty() || open.iter().any(|path| covers(root, path)));
    roots
}

pub fn grown_roots(known: &[PathBuf], open: &[PathBuf]) -> Vec<PathBuf> {
    let mut roots = known.to_vec();
    for path in open {
        if roots.iter().any(|root| covers(root, path)) {
            continue;
        }
        if let Some(folder) = path.parent() {
            roots.retain(|root| !covers(folder, root) || is_too_broad(folder));
            roots.push(folder.to_owned());
        }
    }
    roots
}

fn covers(root: &Path, path: &Path) -> bool {
    if is_too_broad(root) {
        return path.parent() == Some(root);
    }
    path.starts_with(root)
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
    fn follows_open_files() {
        let paths = |list: &[&str]| -> Vec<PathBuf> { list.iter().map(PathBuf::from).collect() };
        let one = roots(&[], &paths(&["/x/work/a/one.md"]));
        assert_eq!(one, paths(&["/x/work/a"]));
        let both = roots(&one, &paths(&["/x/work/a/one.md", "/x/work/b/two.md"]));
        assert_eq!(both, paths(&["/x/work/a", "/x/work/b"]));
        assert_eq!(
            roots(&both, &paths(&["/x/work/a/deep/one.md", "/x/work/b/two.md"])),
            both,
            "a file inside a known folder adds nothing"
        );
        assert_eq!(
            roots(&both, &paths(&["/x/work/b/two.md"])),
            paths(&["/x/work/b"]),
            "a folder goes with its last file"
        );
        assert_eq!(
            roots(&both, &paths(&["/x/work/a/one.md", "/x/work/three.md"])),
            paths(&["/x/work"]),
            "a folder takes in the folders inside it"
        );
        assert_eq!(roots(&both, &[]), both);
        let home = env::home_dir().unwrap();
        let open = [home.join("a.md"), home.join("work/b.md")];
        assert_eq!(roots(&[], &open), [home.clone(), home.join("work")]);
        let mut known = projects(paths(&["/x/a/docs", "/x/b/docs"]), &[]);
        let titles: Vec<&str> = known.iter().map(|project| project.title.as_str()).collect();
        assert_eq!(titles, ["a/docs", "b/docs"]);
        assert_eq!(projects(paths(&["/x/a"]), &[])[0].title, "");
        assert_eq!(projects(paths(&["/x/a", "/x/a.md"]), &[])[1].title, "a.md");
        known[1].listing.files = vec!["one.md".to_owned()];
        assert_eq!(
            projects(paths(&["/x/b"]), &known)[0].listing.files,
            ["docs/one.md"],
            "files are known before the folder is read again"
        );
    }

    #[test]
    fn names_a_folder_inside_a_repository_with_its_parent() {
        let base = env::temp_dir().join(format!("mdv-names-{}", std::process::id()));
        let docs = base.join("site/docs");
        fs::create_dir_all(&docs).unwrap();
        fs::create_dir_all(base.join("site/.git")).unwrap();
        fs::create_dir_all(base.join("plain/docs")).unwrap();
        let titles = |roots: &[PathBuf]| -> Vec<String> {
            let projects = projects(roots.to_vec(), &[]);
            projects.into_iter().map(|project| project.title).collect()
        };
        assert_eq!(titles(&[docs.clone(), base.join("site")]), ["site/docs", "site"]);
        assert_eq!(titles(&[docs, base.join("plain/docs")]), ["site/docs", "docs"]);
        fs::remove_dir_all(&base).unwrap();
    }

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
        assert!(is_too_broad(Path::new("/opt")), "a top folder of the disk");
        assert!(is_too_broad(&env::home_dir().unwrap()));
        assert!(!is_too_broad(&env::home_dir().unwrap().join("notes")));
    }
}
