use std::cell::Cell;

pub struct Utf16Offsets<'a> {
    source: &'a str,
    last: Cell<(usize, usize)>,
}

impl<'a> Utf16Offsets<'a> {
    pub fn new(source: &'a str) -> Self {
        Self {
            source,
            last: Cell::new((0, 0)),
        }
    }

    pub fn at(&self, byte: usize) -> usize {
        let (last, utf16) = self.last.get();
        let offset = if byte >= last {
            utf16 + utf16_len(&self.source[last..byte])
        } else {
            utf16 - utf16_len(&self.source[byte..last])
        };
        self.last.set((byte, offset));
        offset
    }
}

fn utf16_len(text: &str) -> usize {
    text.bytes()
        .map(|byte| usize::from(byte & 0xC0 != 0x80) + usize::from(byte >= 0xF0))
        .sum()
}

pub fn same_ends(old: &[u16], new: &[u16]) -> (usize, usize) {
    let is_low = |unit: Option<&u16>| unit.is_some_and(|unit| (0xDC00..0xE000).contains(unit));
    let mut head = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    while head > 0 && (is_low(old.get(head)) || is_low(new.get(head))) {
        head -= 1;
    }
    let limit = old.len().min(new.len()) - head;
    let pairs = old.iter().rev().zip(new.iter().rev());
    let mut tail = pairs.take(limit).take_while(|(a, b)| a == b).count();
    while tail > 0 && (is_low(old.get(old.len() - tail)) || is_low(new.get(new.len() - tail))) {
        tail -= 1;
    }
    (head, tail)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_cuts_a_character_in_two() {
        for (old, new) in [
            ("a 😀 b", "a 😁 b"),
            ("😀", "😀😀"),
            ("a\u{1F600}", "a\u{1FA00}"),
            ("", "👋"),
            ("same", "same"),
            ("aa", "aaa"),
        ] {
            let [a, b] = [old, new].map(|text| text.encode_utf16().collect::<Vec<_>>());
            let (head, tail) = same_ends(&a, &b);
            let changed = String::from_utf16(&b[head..b.len() - tail]).unwrap();
            let parts = [&a[..head], &a[a.len() - tail..]].map(|part| String::from_utf16(part).unwrap());
            assert_eq!(format!("{}{changed}{}", parts[0], parts[1]), new);
        }
    }

    #[test]
    fn matches_direct_count_in_both_directions() {
        let source = "Привет 👋🏽 **мир** e\u{301} ascii\n".repeat(10);
        let offsets = Utf16Offsets::new(&source);
        let bytes: Vec<usize> = source.char_indices().map(|(byte, _)| byte).collect();
        for &byte in bytes.iter().chain(bytes.iter().rev()) {
            assert_eq!(offsets.at(byte), source[..byte].encode_utf16().count());
        }
        assert_eq!(offsets.at(source.len()), source.encode_utf16().count());
    }
}
