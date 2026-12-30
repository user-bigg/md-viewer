use std::{fs, io, io::Read, path::Path};

use super::{files, highlight, workspace};

const SNIFFED_BYTES: u64 = 8192;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Format {
    #[default]
    Markdown,
    Text,
    Code(Option<usize>),
}

impl Format {
    pub fn of(path: &Path) -> Self {
        let name = path
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        if workspace::is_markdown(&name) {
            return Self::Markdown;
        }
        let kind = path.extension().map(|kind| kind.to_string_lossy().to_lowercase());
        match kind.as_deref() {
            Some("txt" | "text") => Self::Text,
            Some(kind) => Self::Code(highlight::language(kind)),
            None => match highlight::language(&name) {
                Some(language) => Self::Code(Some(language)),
                None => Self::Text,
            },
        }
    }
}

const PICTURES: [&str; 13] = [
    "jpg", "jpeg", "png", "gif", "heic", "heif", "webp", "avif", "tif", "tiff", "bmp", "ico", "pdf",
];

pub fn is_picture_name(path: &Path) -> bool {
    let kind = path.extension().map(|kind| kind.to_string_lossy().to_lowercase());
    kind.is_some_and(|kind| PICTURES.contains(&kind.as_str()))
}

pub fn is_text_name(path: &Path) -> bool {
    let is_drawing = path
        .extension()
        .is_some_and(|kind| kind.eq_ignore_ascii_case("svg"));
    !is_drawing && matches!(Format::of(path), Format::Text | Format::Code(Some(_)))
}

pub fn is_binary(path: &Path) -> bool {
    let mut start = Vec::new();
    let read = fs::File::open(path).and_then(|file| file.take(SNIFFED_BYTES).read_to_end(&mut start));
    read.is_ok() && start.contains(&0)
}

pub fn check(path: &Path) -> io::Result<()> {
    if Format::of(path) == Format::Markdown {
        return files::read(path).map(drop);
    }
    match fs::metadata(path)?.is_file() {
        true => Ok(()),
        false => Err(io::Error::other("it is not a regular file")),
    }
}

pub fn size_of(bytes: u64) -> String {
    let units = ["KB", "MB", "GB"];
    let mut size = bytes as f64;
    let mut unit = "bytes";
    for next in units {
        if size < 1000.0 {
            break;
        }
        (size, unit) = (size / 1000.0, next);
    }
    match unit {
        "bytes" if bytes == 1 => "1 byte".to_owned(),
        "bytes" => format!("{bytes} bytes"),
        _ if size < 10.0 => format!("{size:.1} {unit}"),
        _ => format!("{size:.0} {unit}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_formats_by_name() {
        let of = |name: &str| Format::of(Path::new(name));
        assert_eq!(of("/a/README.MD"), Format::Markdown);
        assert_eq!(of("/a/notes.txt"), Format::Text);
        assert_eq!(of("/a/LICENSE"), Format::Text);
        assert_eq!(of("/a/main.rs"), Format::Code(highlight::language("rust")));
        assert!(highlight::language("rust").is_some());
        assert_eq!(of("/a/data.unknown"), Format::Code(None));
    }

    #[test]
    fn writes_sizes_for_people() {
        let sizes = [1, 20, 999, 1500, 25_000, 3_200_000, 5_000_000_000].map(size_of);
        assert_eq!(
            sizes,
            [
                "1 byte",
                "20 bytes",
                "999 bytes",
                "1.5 KB",
                "25 KB",
                "3.2 MB",
                "5.0 GB"
            ]
        );
    }
}
