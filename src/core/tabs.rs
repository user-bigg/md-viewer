use std::{
    ops::Range,
    path::{Path, PathBuf},
};

use super::{specials, workspace::EXTENSIONS};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label {
    pub name: String,
    pub folder: Option<String>,
}

pub fn labels(paths: &[PathBuf]) -> Vec<Label> {
    labels_with(paths, short_name)
}

pub fn folder_labels(folders: &[PathBuf]) -> Vec<Label> {
    labels_with(folders, |path| {
        let name = path.file_name().unwrap_or(path.as_os_str());
        name.to_string_lossy().into_owned()
    })
}

fn labels_with(paths: &[PathBuf], name_of: impl Fn(&Path) -> String) -> Vec<Label> {
    let names: Vec<String> = paths.iter().map(|path| name_of(path)).collect();
    let folder = |index: usize| {
        let twins: Vec<Vec<String>> = (0..paths.len())
            .filter(|&other| other != index && names[other] == names[index])
            .map(|other| folders(&paths[other]))
            .collect();
        let own = folders(&paths[index]);
        let is_telling = |depth: &usize| twins.iter().all(|twin| twin.get(*depth) != own.get(*depth));
        if twins.is_empty() || own.is_empty() {
            return None;
        }
        if let Some(depth) = (0..own.len()).find(is_telling) {
            return Some(own[depth].clone());
        }
        let is_unique = |count: &usize| twins.iter().all(|twin| twin.get(..*count) != own.get(..*count));
        let count = (1..=own.len()).find(is_unique).unwrap_or(1);
        let part: Vec<&str> = own[..count].iter().rev().map(String::as_str).collect();
        Some(part.join("/"))
    };
    (0..paths.len())
        .map(|index| Label {
            name: specials::shown(&names[index]),
            folder: folder(index).map(|folder| specials::shown(&folder)),
        })
        .collect()
}

const SEPARATOR: char = '\u{1F}';
const LARGEST_PLACE: f64 = 100_000.0;

pub struct RememberedWindow {
    pub paths: Vec<PathBuf>,
    pub current: Option<PathBuf>,
    pub frame: Option<String>,
}

pub fn remembered(paths: &[PathBuf], current: usize, frame: &str) -> String {
    let paths = paths.iter().map(|path| path.to_string_lossy().into_owned());
    let parts: Vec<String> = [current.to_string(), frame.to_owned()]
        .into_iter()
        .chain(paths)
        .collect();
    parts.join(&SEPARATOR.to_string())
}

pub fn recalled(window: &str) -> RememberedWindow {
    let mut parts = window.split(SEPARATOR);
    let current: Option<usize> = parts.next().and_then(|current| current.parse().ok());
    let (paths, others): (Vec<&str>, Vec<&str>) = parts.partition(|part| part.starts_with('/'));
    let paths: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
    RememberedWindow {
        current: current.and_then(|current| paths.get(current).cloned()),
        paths,
        frame: others
            .first()
            .filter(|frame| is_frame(frame))
            .map(|frame| (*frame).to_owned()),
    }
}

pub fn is_frame(text: &str) -> bool {
    let numbers: Option<Vec<f64>> = text
        .split_whitespace()
        .map(|number| {
            number
                .parse()
                .ok()
                .filter(|number: &f64| number.abs() < LARGEST_PLACE)
        })
        .collect();
    numbers.is_some_and(|numbers| numbers.len() >= 4 && numbers[2] > 0.0 && numbers[3] > 0.0)
}

pub fn short_name(path: &Path) -> String {
    let is_document = path
        .extension()
        .is_some_and(|kind| EXTENSIONS.iter().any(|known| kind.eq_ignore_ascii_case(known)));
    let name = if is_document {
        path.file_stem()
    } else {
        path.file_name()
    };
    name.unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

fn folders(path: &Path) -> Vec<String> {
    let parents = path.ancestors().skip(1);
    parents
        .filter_map(|folder| Some(folder.file_name()?.to_string_lossy().into_owned()))
        .collect()
}

#[derive(Debug, PartialEq)]
pub struct Fit {
    pub widths: Vec<f64>,
    pub offset: f64,
    pub hidden: f64,
}

impl Fit {
    pub fn page(&self, room: f64, is_forward: bool) -> f64 {
        let step = room * PAGE_SHARE;
        let mut starts = vec![0.0];
        starts.extend(self.widths.iter().scan(0.0, |end, width| {
            *end += width;
            Some(*end)
        }));
        let start = match is_forward {
            true => {
                let mut ahead = starts.iter().filter(|start| **start > self.offset + 1.0);
                let next = ahead.next().copied().unwrap_or(self.hidden);
                let far = ahead.rfind(|start| **start <= self.offset + step);
                far.copied().unwrap_or(next)
            }
            false => {
                let mut behind = starts.iter().filter(|start| **start < self.offset - 1.0);
                let far = behind.clone().find(|start| **start >= self.offset - step);
                far.or(behind.next_back()).copied().unwrap_or(0.0)
            }
        };
        start.clamp(0.0, self.hidden)
    }
}

const PAGE_SHARE: f64 = 0.75;

pub fn fit(natural: &[f64], room: f64, least: f64, edge: f64, current: Option<usize>, before: f64) -> Fit {
    let mut left = room;
    let mut sorted = natural.to_vec();
    sorted.sort_by(f64::total_cmp);
    let mut limit = f64::MAX;
    for (index, width) in sorted.iter().enumerate() {
        let share = left / (sorted.len() - index) as f64;
        if *width > share {
            limit = share.max(least).floor();
            break;
        }
        left -= width;
    }
    let widths: Vec<f64> = natural.iter().map(|width| width.min(limit)).collect();
    let total: f64 = widths.iter().sum();
    let offset = current.map_or(before, |current| {
        let start: f64 = widths.iter().take(current).sum();
        let end = start + widths.get(current).unwrap_or(&0.0);
        before.max(end + edge - room).min(start - edge)
    });
    let hidden = (total - room).max(0.0);
    Fit {
        widths,
        offset: offset.clamp(0.0, hidden),
        hidden,
    }
}

pub fn shown_beside(count: usize, current: usize, fits: usize, first: usize) -> Range<usize> {
    let shown = count.min(fits.max(1));
    let least = (current + 1).saturating_sub(shown);
    let start = first.clamp(least, current.max(least)).min(count - shown);
    start..start + shown
}

pub fn glide(from: f64, to: f64, time: f64, pace: f64) -> f64 {
    let next = to + (from - to) * (-time / pace).exp();
    if (next - to).abs() < 0.25 { to } else { next }
}

const LONGEST_TRAIL: usize = 100;

pub struct Trail<P> {
    visits: Vec<Visit<P>>,
    place: usize,
}

struct Visit<P> {
    path: PathBuf,
    spot: Option<P>,
}

impl<P> Default for Trail<P> {
    fn default() -> Self {
        Self {
            visits: Vec::new(),
            place: 0,
        }
    }
}

impl<P: Copy> Trail<P> {
    pub fn visit(&mut self, path: &Path) {
        if self.visits.get(self.place).is_some_and(|now| now.path == path) {
            return;
        }
        self.add(path.to_owned(), None);
    }

    pub fn jump(&mut self, left: P, reached: P) {
        if let Some(now) = self.visits.get_mut(self.place) {
            now.spot = Some(left);
            let path = now.path.clone();
            self.add(path, Some(reached));
        }
    }

    fn add(&mut self, path: PathBuf, spot: Option<P>) {
        self.visits.truncate(self.place + 1);
        self.visits.push(Visit { path, spot });
        if self.visits.len() > LONGEST_TRAIL {
            self.visits.remove(0);
        }
        self.place = self.visits.len() - 1;
    }

    pub fn step(
        &mut self,
        is_back: bool,
        left: Option<P>,
        can_open: impl Fn(&Path) -> bool,
    ) -> Option<(PathBuf, Option<P>)> {
        let now = self.visits.get(self.place)?.path.clone();
        let is_wanted = |index: &usize| {
            let visit = &self.visits[*index];
            (visit.path != now || visit.spot.is_some()) && can_open(&visit.path)
        };
        let found = if is_back {
            (0..self.place).rev().find(is_wanted)
        } else {
            (self.place + 1..self.visits.len()).find(is_wanted)
        };
        let found = found?;
        let before = &mut self.visits[self.place];
        before.spot = before.spot.and(left);
        self.place = found;
        let visit = &self.visits[found];
        let spot = visit.spot.filter(|_| visit.path == now);
        Some((visit.path.clone(), spot))
    }

    pub fn rename(&mut self, old: &Path, new: &Path) {
        for visit in self.visits.iter_mut().filter(|visit| visit.path == old) {
            new.clone_into(&mut visit.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(paths: &[&str]) -> Vec<String> {
        let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
        let labels = labels(&paths).into_iter();
        labels
            .map(|label| match label.folder {
                Some(folder) => format!("{} {folder}", label.name),
                None => label.name,
            })
            .collect()
    }

    #[test]
    fn tells_equal_names_apart() {
        assert_eq!(shown(&["/a/one.md", "/b/two.txt"]), ["one", "two.txt"]);
        assert_eq!(
            shown(&["/a/README.md", "/b/README.md", "/b/keys.md"]),
            ["README a", "README b", "keys"]
        );
        assert_eq!(
            shown(&["/a/docs/README.md", "/b/docs/README.md"]),
            ["README a", "README b"],
            "a folder with the same name tells nothing"
        );
        assert_eq!(shown(&["/README.md", "/b/README.md"]), ["README", "README b"]);
        assert_eq!(
            shown(&["/a/x/README.md", "/b/x/README.md", "/a/y/README.md"]),
            ["README a/x", "README b", "README y"]
        );
        assert_eq!(shown(&["/a/x.md", "/a/x.markdown"]), ["x a", "x a"]);
    }

    #[test]
    fn remembers_a_window() {
        let paths = ["/a/one, two.md", "/b/три.md"].map(PathBuf::from);
        let window = recalled(&remembered(&paths, 1, "1 2 3 4"));
        assert_eq!(window.paths, paths);
        assert_eq!(window.current.as_ref(), Some(&paths[1]));
        assert_eq!(window.frame.as_deref(), Some("1 2 3 4"));
        assert!(recalled("").paths.is_empty());
        for frame in [
            "nan nan nan nan",
            "1 2 0 4",
            "1 2 3",
            "1 2 inf 4",
            "1 2 3 1e300",
            "x",
        ] {
            assert_eq!(recalled(&remembered(&paths, 0, frame)).frame, None, "{frame}");
        }
        assert!(is_frame("306 141 960 760 0 0 1512 949 ") && is_frame("-1200 -5 960 760"));
        let plain = recalled("9\u{1F}/a.md");
        assert_eq!((plain.paths.len(), plain.current, plain.frame), (1, None, None));
    }

    #[test]
    fn shortens_only_long_tabs() {
        assert_eq!(
            fit(&[50.0, 80.0], 200.0, 40.0, 0.0, Some(0), 30.0).widths,
            [50.0, 80.0]
        );
        let tight = fit(&[50.0, 300.0, 200.0], 250.0, 40.0, 0.0, Some(0), 0.0);
        assert_eq!(tight.widths, [50.0, 100.0, 100.0]);
        assert_eq!(tight.offset, 0.0);
        assert_eq!(fit(&[], 100.0, 40.0, 0.0, None, 0.0).widths, [0.0; 0]);
    }

    #[test]
    fn keeps_the_current_tab_in_view() {
        let crowd = [100.0; 10];
        let at = |current, before| fit(&crowd, 200.0, 50.0, 0.0, Some(current), before).offset;
        assert_eq!(at(0, 90.0), 0.0);
        assert_eq!(at(5, 0.0), 100.0);
        assert_eq!(at(9, 0.0), 300.0);
        assert_eq!(at(9, 900.0), 300.0);
        assert_eq!(at(3, 100.0), 100.0, "a visible tab does not move the row");
    }

    #[test]
    fn walks_through_a_crowded_row() {
        let crowd = [100.0; 10];
        let at = |current, before| fit(&crowd, 400.0, 100.0, 30.0, current, before);
        assert_eq!(
            at(Some(5), 0.0).offset,
            230.0,
            "an arrow does not cover the current tab"
        );
        assert_eq!(at(Some(0), 500.0).offset, 0.0);
        assert_eq!(at(Some(9), 0.0).offset, 600.0);
        assert_eq!(at(None, 250.0).offset, 250.0, "a scrolled row stays");
        assert_eq!(at(None, 9_000.0).offset, 600.0);
        assert_eq!(at(None, -50.0).offset, 0.0);
        let mut row = at(None, 0.0);
        let mut stops = Vec::new();
        while row.offset < row.hidden {
            row.offset = row.page(400.0, true);
            stops.push(row.offset);
        }
        assert_eq!(stops, [300.0, 600.0]);
        assert_eq!(row.page(400.0, false), 300.0);
        let wide = fit(&[500.0, 500.0], 100.0, 500.0, 0.0, None, 0.0);
        assert!(wide.page(100.0, true) > 0.0, "a page always moves");
    }

    #[test]
    fn shows_only_pages_that_fit() {
        assert_eq!(shown_beside(3, 0, 5, 0), 0..3);
        assert_eq!(shown_beside(4, 0, 2, 1), 0..2);
        assert_eq!(shown_beside(4, 3, 2, 0), 2..4);
        assert_eq!(shown_beside(4, 2, 1, 0), 2..3);
        assert_eq!(
            shown_beside(3, 1, 2, 1),
            1..3,
            "a visible page stays in its place"
        );
        assert_eq!(shown_beside(0, 0, 3, 0), 0..0);
    }

    #[test]
    fn glides_without_overshooting() {
        let mut place = 0.0;
        for _ in 0..200 {
            let next = glide(place, 100.0, 1.0 / 120.0, 0.055);
            assert!(next >= place && next <= 100.0);
            place = next;
        }
        assert_eq!(place, 100.0);
        assert_eq!(glide(5.0, 9.0, 10.0, 0.055), 9.0);
    }

    #[test]
    fn walks_back_and_forward() {
        let mut trail = Trail::<usize>::default();
        let any = |_: &Path| true;
        let walk = |trail: &mut Trail<usize>, is_back, can_open: fn(&Path) -> bool| {
            trail.step(is_back, Some(0), can_open).map(|(path, _)| path)
        };
        assert_eq!(walk(&mut trail, true, any), None);
        for name in ["a", "b", "b", "c"] {
            trail.visit(Path::new(name));
        }
        assert_eq!(walk(&mut trail, false, any), None);
        assert_eq!(walk(&mut trail, true, any), Some("b".into()));
        assert_eq!(walk(&mut trail, true, any), Some("a".into()));
        assert_eq!(walk(&mut trail, true, any), None);
        assert_eq!(
            walk(&mut trail, false, |path| path != Path::new("b")),
            Some("c".into()),
            "a lost file is passed over"
        );
        walk(&mut trail, true, any);
        trail.visit(Path::new("d"));
        assert_eq!(
            walk(&mut trail, false, any),
            None,
            "a new way forgets the old one"
        );
        trail.rename(Path::new("b"), Path::new("e"));
        assert_eq!(walk(&mut trail, true, any), Some("e".into()));
        for place in 0..LONGEST_TRAIL * 2 {
            trail.visit(Path::new(&place.to_string()));
        }
        let steps = std::iter::from_fn(|| walk(&mut trail, true, any)).count();
        assert_eq!(steps, LONGEST_TRAIL - 1, "old visits are forgotten");
    }

    #[test]
    fn walks_through_jumps_in_one_file() {
        let mut trail = Trail::default();
        let step = |trail: &mut Trail<i32>, is_back, left| {
            let step = trail.step(is_back, Some(left), |_| true)?;
            Some((step.0.to_str().unwrap().to_owned(), step.1))
        };
        let at = |path: &str, spot| Some((path.to_owned(), spot));
        trail.visit(Path::new("a"));
        trail.jump(10, 500);
        trail.jump(510, 900);
        trail.visit(Path::new("a"));
        assert_eq!(step(&mut trail, true, 920), at("a", Some(510)));
        assert_eq!(step(&mut trail, true, 515), at("a", Some(10)));
        assert_eq!(step(&mut trail, true, 0), None);
        assert_eq!(step(&mut trail, false, 12), at("a", Some(515)));
        assert_eq!(step(&mut trail, false, 520), at("a", Some(920)));
        trail.visit(Path::new("b"));
        assert_eq!(
            step(&mut trail, true, 7),
            at("a", None),
            "a file remembers its place itself"
        );
        assert_eq!(step(&mut trail, true, 930), at("a", Some(520)));
    }
}
