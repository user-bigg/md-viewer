use std::ops::Range;

const MOST_EDITS: usize = 1500;
const MOST_WORDS: usize = 6000;
const FIRST_IDEOGRAPH: char = '\u{2E80}';

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub old: Range<usize>,
    pub new: Range<usize>,
}

pub fn changes(old: &str, new: &str) -> Vec<Change> {
    let old: Vec<&str> = lines(old);
    let new: Vec<&str> = lines(new);
    let head = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let tail = old[head..]
        .iter()
        .rev()
        .zip(new[head..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let (a, b) = (&old[head..old.len() - tail], &new[head..new.len() - tail]);
    if a.is_empty() && b.is_empty() {
        return Vec::new();
    }
    let whole = || {
        vec![Change {
            old: 0..a.len(),
            new: 0..b.len(),
        }]
    };
    let found = compare(a, b).unwrap_or_else(whole);
    found
        .into_iter()
        .map(|change| Change {
            old: change.old.start + head..change.old.end + head,
            new: change.new.start + head..change.new.end + head,
        })
        .collect()
}

pub fn moved(line: usize, changes: &[Change]) -> usize {
    let mut shift = 0;
    for change in changes {
        if line < change.old.start {
            break;
        }
        if line < change.old.end {
            let inside = line - change.old.start;
            return change.new.start + inside.min(change.new.len().saturating_sub(1));
        }
        shift = change.new.end as isize - change.old.end as isize;
    }
    line.saturating_add_signed(shift)
}

pub fn counterpart(line: usize, changes: &[Change]) -> (usize, bool) {
    let around = changes.iter().find(|change| change.old.contains(&line));
    match around {
        Some(change) if line - change.old.start >= change.new.len() => (change.new.end, false),
        _ => (moved(line, changes), true),
    }
}

pub fn lines(text: &str) -> Vec<&str> {
    text.split_inclusive('\n')
        .map(|line| line.trim_end_matches(['\n', '\r']))
        .collect()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Differences {
    pub changes: Vec<Change>,
    pub gone: Vec<Range<usize>>,
    pub added: Vec<Range<usize>>,
}

pub fn differences(old: &str, new: &str) -> Differences {
    let changes = changes(old, new);
    let (mut gone, mut added) = (Vec::new(), Vec::new());
    let (mut before, mut after) = (Reader::new(old), Reader::new(new));
    for change in &changes {
        let (a, b) = (before.words(&change.old), after.words(&change.new));
        let (from, to) = different(&a, &b);
        gone.extend(joined(&a, &from));
        added.extend(joined(&b, &to));
    }
    Differences { changes, gone, added }
}

pub fn starts(text: &str) -> Vec<usize> {
    let mut start = 0;
    let mut starts = vec![0];
    for line in text.split_inclusive('\n') {
        start += line.encode_utf16().count();
        starts.push(start);
    }
    starts
}

pub fn flipped(changes: &[Change]) -> Vec<Change> {
    let flip = |change: &Change| Change {
        old: change.new.clone(),
        new: change.old.clone(),
    };
    changes.iter().map(flip).collect()
}

struct Word<'a> {
    text: &'a str,
    start: usize,
}

impl Word<'_> {
    fn end(&self) -> usize {
        self.start + self.text.encode_utf16().count()
    }

    fn is_blank(&self) -> bool {
        self.text.trim().is_empty()
    }
}

struct Reader<'a> {
    lines: std::str::SplitInclusive<'a, char>,
    line: usize,
    place: usize,
}

impl<'a> Reader<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            lines: text.split_inclusive('\n'),
            line: 0,
            place: 0,
        }
    }

    fn words(&mut self, range: &Range<usize>) -> Vec<Word<'a>> {
        let mut words = Vec::new();
        while self.line < range.end {
            let Some(line) = self.lines.next() else {
                break;
            };
            let is_wanted = self.line >= range.start;
            self.line += 1;
            if !is_wanted {
                self.place += line.encode_utf16().count();
                continue;
            }
            for text in split_words(line) {
                let word = Word {
                    text,
                    start: self.place,
                };
                self.place = word.end();
                words.push(word);
            }
        }
        words
    }
}

fn split_words(line: &str) -> impl Iterator<Item = &str> {
    #[derive(PartialEq, Eq)]
    enum Kind {
        Word,
        Space,
        Single,
    }
    let kind = |letter: char| match letter {
        '\n' | '\r' => Kind::Single,
        _ if letter.is_whitespace() => Kind::Space,
        _ if letter >= FIRST_IDEOGRAPH => Kind::Single,
        _ if letter.is_alphanumeric() => Kind::Word,
        _ => Kind::Single,
    };
    let mut rest = line;
    std::iter::from_fn(move || {
        let mut letters = rest.char_indices();
        let (_, first) = letters.next()?;
        let first = kind(first);
        let end = letters.find(|(_, letter)| first == Kind::Single || kind(*letter) != first);
        let (word, after) = rest.split_at(end.map_or(rest.len(), |(place, _)| place));
        rest = after;
        Some(word)
    })
}

fn different(a: &[Word], b: &[Word]) -> (Vec<bool>, Vec<bool>) {
    let whole = || (vec![true; a.len()], vec![true; b.len()]);
    if a.is_empty() || b.is_empty() || a.len() + b.len() > MOST_WORDS {
        return whole();
    }
    let old: Vec<&str> = a.iter().map(|word| word.text).collect();
    let new: Vec<&str> = b.iter().map(|word| word.text).collect();
    let Some(found) = compare(&old, &new) else {
        return whole();
    };
    let (mut from, mut to) = (vec![false; a.len()], vec![false; b.len()]);
    for change in found {
        from[change.old].fill(true);
        to[change.new].fill(true);
    }
    let count = |words: &[Word], is_changed: &[bool]| {
        let pairs = words.iter().zip(is_changed).filter(|(word, _)| !word.is_blank());
        let (all, kept) = pairs.fold((0, 0), |(all, kept), (_, is_changed)| {
            (all + 1, kept + usize::from(!is_changed))
        });
        (all, kept)
    };
    let ((all, kept), (more, also)) = (count(a, &from), count(b, &to));
    if kept + also < all.min(more) {
        return whole();
    }
    (from, to)
}

fn joined(words: &[Word], is_changed: &[bool]) -> Vec<Range<usize>> {
    let mut ranges: Vec<Range<usize>> = Vec::new();
    let mut is_near = false;
    for (word, is_changed) in words.iter().zip(is_changed) {
        if word.is_blank() {
            is_near &= !word.text.contains(['\n', '\r']);
            continue;
        }
        if !is_changed {
            is_near = false;
            continue;
        }
        match ranges.last_mut().filter(|_| is_near) {
            Some(last) => last.end = word.end(),
            None => ranges.push(word.start..word.end()),
        }
        is_near = true;
    }
    ranges
}

fn compare(a: &[&str], b: &[&str]) -> Option<Vec<Change>> {
    let (n, m) = (a.len() as isize, b.len() as isize);
    let most = (a.len() + b.len()).min(MOST_EDITS) as isize;
    let center = most + 1;
    let mut furthest = vec![0isize; (most * 2 + 3) as usize];
    let mut trace = Vec::new();
    for edits in 0..=most {
        trace.push(furthest[(center - edits - 1) as usize..=(center + edits + 1) as usize].to_vec());
        for diagonal in (-edits..=edits).step_by(2) {
            let at = |diagonal: isize| furthest[(center + diagonal) as usize];
            let is_down = diagonal == -edits || diagonal != edits && at(diagonal - 1) < at(diagonal + 1);
            let mut x = if is_down {
                at(diagonal + 1)
            } else {
                at(diagonal - 1) + 1
            };
            let mut y = x - diagonal;
            while x < n && y < m && a[x as usize] == b[y as usize] {
                (x, y) = (x + 1, y + 1);
            }
            furthest[(center + diagonal) as usize] = x;
            if x >= n && y >= m {
                return Some(walk_back(&trace, n, m));
            }
        }
    }
    None
}

fn walk_back(trace: &[Vec<isize>], n: isize, m: isize) -> Vec<Change> {
    let (mut x, mut y) = (n, m);
    let mut found: Vec<Change> = Vec::new();
    for (edits, furthest) in trace.iter().enumerate().rev() {
        let edits = edits as isize;
        let at = |diagonal: isize| furthest[(diagonal + edits + 1) as usize];
        let diagonal = x - y;
        if edits == 0 {
            break;
        }
        let is_down = diagonal == -edits || diagonal != edits && at(diagonal - 1) < at(diagonal + 1);
        let before = if is_down { diagonal + 1 } else { diagonal - 1 };
        let start = at(before);
        let (from_x, from_y) = (start, start - before);
        let (to_x, to_y) = if is_down {
            (from_x, from_y + 1)
        } else {
            (from_x + 1, from_y)
        };
        let step = Change {
            old: from_x as usize..to_x as usize,
            new: from_y as usize..to_y as usize,
        };
        match found.last_mut() {
            Some(last) if last.old.start == step.old.end && last.new.start == step.new.end => {
                (last.old.start, last.new.start) = (step.old.start, step.new.start);
            }
            _ => found.push(step),
        }
        (x, y) = (from_x, from_y);
    }
    found.reverse();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(old: &str, new: &str) -> String {
        let (a, b) = (lines(old), lines(new));
        let mut result: Vec<&str> = Vec::new();
        let mut at = 0;
        for change in changes(old, new) {
            result.extend(&a[at..change.old.start]);
            result.extend(&b[change.new.clone()]);
            at = change.old.end;
        }
        result.extend(&a[at..]);
        result.join("\n")
    }

    #[test]
    fn finds_what_changed() {
        let old = "a\nb\nc\nd\ne\n";
        assert!(changes(old, old).is_empty());
        assert_eq!(changes(old, "a\nB\nc\nd\ne\n"), [Change { old: 1..2, new: 1..2 }]);
        assert_eq!(changes(old, "a\nb\nd\ne\n"), [Change { old: 2..3, new: 2..2 }]);
        assert_eq!(
            changes(old, "a\nb\nc\nx\ny\nd\ne\n"),
            [Change { old: 3..3, new: 3..5 }]
        );
        assert_eq!(changes("", "a\n"), [Change { old: 0..0, new: 0..1 }]);
        assert_eq!(changes("a\r\nb", "a\nb"), [], "line endings do not count");
    }

    #[test]
    fn turns_one_text_into_the_other() {
        let mut seed = 7u64;
        let mut random = |most: u64| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % most
        };
        for _ in 0..500 {
            let text = |random: &mut dyn FnMut(u64) -> u64| -> String {
                (0..random(12)).map(|_| format!("{}\n", random(4))).collect()
            };
            let (old, new) = (text(&mut random), text(&mut random));
            assert_eq!(apply(&old, &new), lines(&new).join("\n"), "{old:?} {new:?}");
        }
        let long: String = (0..4000).map(|line| format!("{line}\n")).collect();
        let other: String = (0..4000).map(|line| format!("x{line}\n")).collect();
        assert_eq!(changes(&long, &other).len(), 1, "too different to compare");
    }

    #[test]
    fn follows_a_line() {
        let found = [Change { old: 2..3, new: 2..5 }, Change { old: 6..8, new: 8..8 }];
        let places = [0, 2, 3, 6, 7, 8].map(|line| moved(line, &found));
        assert_eq!(places, [0, 2, 5, 8, 8, 8]);
    }

    #[test]
    fn finds_the_words_that_differ() {
        let shown = |old: &str, new: &str| {
            let found = differences(old, new);
            let cut = |text: &str, ranges: &[Range<usize>]| -> Vec<String> {
                let units: Vec<u16> = text.encode_utf16().collect();
                let cut = |range: &Range<usize>| String::from_utf16(&units[range.clone()]).unwrap();
                ranges.iter().map(cut).collect()
            };
            (cut(old, &found.gone), cut(new, &found.added))
        };
        let texts = |gone: &[&str], added: &[&str]| -> (Vec<String>, Vec<String>) {
            let owned = |texts: &[&str]| texts.iter().map(|text| (*text).to_owned()).collect();
            (owned(gone), owned(added))
        };
        assert_eq!(
            shown(
                "same\nThe tea is 😀 ready now.\n",
                "same\nThe tea is 😀 cold now.\n"
            ),
            texts(&["ready"], &["cold"])
        );
        assert_eq!(
            shown("I like green tea a lot.\n", "I like tea a lot, really.\n"),
            texts(&["green"], &[", really"])
        );
        assert_eq!(
            shown("one\n\nold text\nmore\n\ntwo\n", "one\n\ntwo\n"),
            texts(&["old text", "more"], &[])
        );
        assert_eq!(
            shown(
                "Nothing here stays.\n",
                "Quite another sentence, longer than before.\n"
            ),
            texts(
                &["Nothing here stays."],
                &["Quite another sentence, longer than before."]
            ),
            "a rewritten line is not cut into pieces"
        );
        assert_eq!(shown("喝绿茶吧\n", "喝红茶吧\n"), texts(&["绿"], &["红"]));
        assert_eq!(shown("a b\r\n", "a b\n"), texts(&[], &[]));
        assert_eq!(shown("same", "same"), texts(&[], &[]));
    }

    #[test]
    fn a_line_is_found_on_the_other_side() {
        let changes = changes("a\nb\nc\nd\n", "a\nx\ny\nz\nc\nd\n");
        assert_eq!(moved(3, &changes), 5);
        assert_eq!(moved(5, &flipped(&changes)), 3);
        assert_eq!(moved(3, &flipped(&changes)), 1);
        assert_eq!(counterpart(3, &changes), (5, true));
        assert_eq!(counterpart(1, &changes), (1, true));
        assert_eq!(counterpart(3, &flipped(&changes)), (2, false));
        assert_eq!(starts("a\n😀b\nc"), [0, 2, 6, 7]);
    }
}
