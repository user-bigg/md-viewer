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

#[cfg(test)]
mod tests {
    use super::Utf16Offsets;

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

    #[test]
    fn handles_empty_text() {
        assert_eq!(Utf16Offsets::new("").at(0), 0);
    }
}
