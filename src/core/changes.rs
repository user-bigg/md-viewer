use std::ops::Range;

const MOST_EDITS: usize = 1500;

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

pub fn lines(text: &str) -> Vec<&str> {
    text.split_inclusive('\n')
        .map(|line| line.trim_end_matches(['\n', '\r']))
        .collect()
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
}
