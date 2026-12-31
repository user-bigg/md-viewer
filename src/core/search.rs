use std::{
    collections::HashMap,
    ops::Range,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use nucleo_matcher::{
    Config, Matcher, Utf32Str,
    pattern::{AtomKind, CaseMatching, Normalization, Pattern},
};

use super::{files, volumes::is_downloaded};

const MAX_FOUND: usize = 200;
const MAX_FROM_FILE: usize = 20;
const SNIPPET_BEFORE: usize = 30;
const SNIPPET_LENGTH: usize = 160;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Folder,
    New,
    Finder,
    Nothing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub kind: Kind,
    pub file: String,
    pub path: PathBuf,
    pub title: String,
    pub marks: Vec<Range<usize>>,
    pub place: Option<Range<usize>>,
}

impl Found {
    pub fn named(file: String, path: PathBuf, kind: Kind) -> Self {
        Self {
            kind,
            title: file.clone(),
            file,
            path,
            marks: Vec::new(),
            place: None,
        }
    }
}

pub fn names(files: &[(String, PathBuf)], query: &str, decomposed: &str, recent: &[PathBuf]) -> Vec<Found> {
    let query = query.trim();
    let plain = |(file, path): &(String, PathBuf)| Found::named(file.clone(), path.clone(), Kind::File);
    if query.is_empty() {
        let places: HashMap<&PathBuf, usize> = recent.iter().zip(0..).collect();
        let place = |file: &&(String, PathBuf)| places.get(&file.1).copied();
        let mut known: Vec<_> = files.iter().filter(|file| place(file).is_some()).collect();
        known.sort_by_key(place);
        let others = files.iter().filter(|file| place(file).is_none());
        return known
            .into_iter()
            .chain(others)
            .take(MAX_FOUND)
            .map(plain)
            .collect();
    }
    let mut matcher = Matcher::new(Config::DEFAULT.match_paths());
    let mut spellings = vec![query];
    spellings.extend(Some(decomposed.trim()).filter(|other| *other != query));
    let patterns: Vec<Pattern> = spellings
        .into_iter()
        .map(|query| Pattern::new(query, CaseMatching::Smart, Normalization::Smart, AtomKind::Fuzzy))
        .collect();
    let mut buffer = Vec::new();
    let mut scored: Vec<(u32, &(String, PathBuf), &Pattern)> = files
        .iter()
        .filter_map(|entry| {
            let file = &entry.0;
            let name = file.rsplit('/').next().unwrap_or(file);
            let scores = patterns.iter().filter_map(|pattern| {
                let whole = pattern.score(chars(file, &mut buffer), &mut matcher)?;
                let name = pattern.score(chars(name, &mut buffer), &mut matcher);
                Some((whole + name.map_or(0, |score| score + 20), entry, pattern))
            });
            scores.max_by_key(|(score, ..)| *score)
        })
        .collect();
    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then(a.1.0.len().cmp(&b.1.0.len()))
            .then(a.1.cmp(b.1))
    });
    scored.truncate(MAX_FOUND);
    scored
        .into_iter()
        .map(|(_, entry, pattern)| {
            let file = &entry.0;
            let mut indices = Vec::new();
            pattern.indices(chars(file, &mut buffer), &mut matcher, &mut indices);
            indices.sort_unstable();
            indices.dedup();
            Found {
                marks: utf16_marks(file, &indices),
                ..plain(entry)
            }
        })
        .collect()
}

fn chars<'a>(text: &'a str, buffer: &'a mut Vec<char>) -> Utf32Str<'a> {
    if text.is_ascii() {
        return Utf32Str::Ascii(text.as_bytes());
    }
    buffer.clear();
    buffer.extend(text.chars());
    Utf32Str::Unicode(buffer)
}

fn utf16_marks(text: &str, chars: &[u32]) -> Vec<Range<usize>> {
    let mut marks: Vec<Range<usize>> = Vec::new();
    let mut offset = 0;
    for (index, ch) in text.chars().enumerate() {
        let end = offset + ch.len_utf16();
        let is_accent = matches!(ch, '\u{300}'..='\u{36F}');
        let is_accent_of_mark = is_accent && marks.last().is_some_and(|last| last.end == offset);
        if is_accent_of_mark || chars.binary_search(&(index as u32)).is_ok() {
            match marks.last_mut() {
                Some(last) if last.end == offset => last.end = end,
                _ => marks.push(offset..end),
            }
        }
        offset = end;
    }
    marks
}

pub fn contents(
    files: &[(String, PathBuf)],
    query: &str,
    unsaved: &HashMap<PathBuf, String>,
    cancel: &AtomicBool,
) -> Vec<Found> {
    let mut found = Vec::new();
    let query = query.trim();
    if query.is_empty() {
        return found;
    }
    let needle = Needle::new(query);
    for (file, path) in files {
        if cancel.load(Ordering::Relaxed) || found.len() >= MAX_FOUND {
            break;
        }
        let text = match unsaved.get(path) {
            Some(text) => text.clone(),
            None => {
                let is_here = path.metadata().is_ok_and(|metadata| is_downloaded(&metadata));
                match is_here.then(|| files::read(path)) {
                    Some(Ok(text)) => text,
                    _ => continue,
                }
            }
        };
        find_in(
            (file, path),
            text.strip_prefix('\u{feff}').unwrap_or(&text),
            &needle,
            &mut found,
        );
    }
    found.truncate(MAX_FOUND);
    found
}

struct Needle {
    text: String,
    is_exact: bool,
}

impl Needle {
    fn new(query: &str) -> Self {
        let is_exact = query.chars().any(char::is_uppercase);
        Self {
            text: if is_exact {
                query.to_owned()
            } else {
                query.to_lowercase()
            },
            is_exact,
        }
    }

    fn find(&self, line: &str) -> Option<Range<usize>> {
        if self.is_exact || line.is_ascii() && self.text.is_ascii() {
            let lower;
            let line = if self.is_exact {
                line
            } else {
                lower = line.to_ascii_lowercase();
                &lower
            };
            let start = line.find(&self.text)?;
            return Some(start..start + self.text.len());
        }
        let mut lower = String::with_capacity(line.len());
        let mut origins = Vec::with_capacity(line.len());
        for (index, ch) in line.char_indices() {
            for small in ch.to_lowercase() {
                origins.extend(std::iter::repeat_n(index, small.len_utf8()));
                lower.push(small);
            }
        }
        let start = lower.find(&self.text)?;
        let last = origins[start + self.text.len() - 1];
        let end = last + line[last..].chars().next().map_or(0, char::len_utf8);
        Some(origins[start]..end)
    }
}

fn find_in((file, path): (&str, &Path), text: &str, needle: &Needle, found: &mut Vec<Found>) {
    let mut line_start = 0;
    let mut count = 0;
    for line in text.split_inclusive(['\n', '\r']) {
        if count >= MAX_FROM_FILE {
            return;
        }
        if let Some(place) = needle.find(line) {
            count += 1;
            let start = line_start + utf16_len(&line[..place.start]);
            let length = utf16_len(&line[place.clone()]);
            let (title, mark) = snippet(line, &place);
            found.push(Found {
                kind: Kind::File,
                path: path.to_owned(),
                file: file.to_owned(),
                title,
                marks: vec![mark],
                place: Some(start..start + length),
            });
        }
        line_start += utf16_len(line);
    }
}

fn snippet(line: &str, place: &Range<usize>) -> (String, Range<usize>) {
    let before = line[..place.start].trim_start();
    let skipped = before.chars().count().saturating_sub(SNIPPET_BEFORE);
    let mut title: String = if skipped > 0 {
        "…".chars().chain(before.chars().skip(skipped)).collect()
    } else {
        before.to_owned()
    };
    let start = utf16_len(&title);
    title.push_str(&line[place.clone()]);
    let mark = start..utf16_len(&title);
    title.extend(line[place.end..].trim_end().chars().take(SNIPPET_LENGTH));
    (title.replace('\t', " "), mark)
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(names: &[&str]) -> Vec<(String, PathBuf)> {
        let names = names.iter();
        names
            .map(|&name| (name.to_owned(), PathBuf::from(name)))
            .collect()
    }

    fn found(files_: &[(String, PathBuf)], query: &str) -> Vec<String> {
        names(files_, query, query, &[])
            .into_iter()
            .map(|found| found.file)
            .collect()
    }

    #[test]
    fn finds_names_by_a_few_letters() {
        let all = files(&[
            "docs/architecture.md",
            "docs/design.md",
            "README.md",
            "заметки/Список дел.md",
        ]);
        assert_eq!(found(&all, "arch")[0], "docs/architecture.md");
        assert_eq!(found(&all, "dsgn")[0], "docs/design.md");
        assert_eq!(found(&all, "спис")[0], "заметки/Список дел.md");
        assert_eq!(found(&all, "docs des"), ["docs/design.md"]);
        assert!(found(&all, "zzz").is_empty());
        let marks = &names(&all, "спис", "спис", &[])[0].marks;
        assert_eq!((marks.len(), marks[0].clone()), (1, 8..12));
    }

    #[test]
    fn prefers_file_names_and_shows_recent_first() {
        let all = files(&["design/old/notes.md", "docs/design.md"]);
        assert_eq!(found(&all, "design")[0], "docs/design.md");
        let decomposed = files(&["Мои\u{306} план.md"]);
        let found = names(&decomposed, "мой п", "мои\u{306} п", &[]);
        assert_eq!(found[0].marks[0], 0..4, "Finder stores й as two characters");
        let recent = ["docs/design.md", "gone.md"].map(PathBuf::from);
        let empty = names(&all, " ", " ", &recent);
        assert_eq!(empty[0].file, "docs/design.md");
        assert_eq!(empty.len(), 2);
    }

    #[test]
    fn finds_text_with_exact_places() {
        let folder = std::env::temp_dir().join(format!("mdv-search-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let text = "\u{feff}👋 Привет\r\nsecond ПРИВЕТ line\nother";
        std::fs::write(folder.join("a.md"), text).unwrap();
        std::fs::write(folder.join("b.md"), "nothing").unwrap();
        let listed = ["a.md", "b.md", "gone.md"].map(|name| (name.to_owned(), folder.join(name)));
        let go = AtomicBool::new(false);
        let search = |query: &str, unsaved: &HashMap<_, _>| contents(&listed, query, unsaved, &go);
        let all = search("привет", &HashMap::new());
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].place, Some(3..9));
        assert_eq!(all[1].place, Some(18..24));
        assert_eq!(all[1].title, "second ПРИВЕТ line");
        assert_eq!(all[1].marks[0], 7..13);
        assert_eq!(
            search("Привет", &HashMap::new()).len(),
            1,
            "a capital letter makes the search exact"
        );
        let unsaved = HashMap::from([(folder.join("b.md"), "мой привет".to_owned())]);
        assert_eq!(search("привет", &unsaved).len(), 3);
        let many = HashMap::from([(folder.join("b.md"), "новое\n".repeat(50))]);
        assert_eq!(
            search("новое", &many).len(),
            MAX_FROM_FILE,
            "one file leaves room for others"
        );
        go.store(true, Ordering::Relaxed);
        assert!(search("привет", &HashMap::new()).is_empty());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
