const STEP: usize = 256;

pub struct Utf16Offsets<'a> {
    source: &'a str,
    checkpoints: Vec<(usize, usize)>,
}

impl<'a> Utf16Offsets<'a> {
    pub fn new(source: &'a str) -> Self {
        let mut checkpoints = vec![(0, 0)];
        let mut utf16 = 0;
        for (byte, ch) in source.char_indices() {
            if byte >= checkpoints.len() * STEP {
                checkpoints.push((byte, utf16));
            }
            utf16 += ch.len_utf16();
        }
        Self { source, checkpoints }
    }

    pub fn at(&self, byte: usize) -> usize {
        let index = self.checkpoints.partition_point(|point| point.0 <= byte) - 1;
        let (start, utf16) = self.checkpoints[index];
        utf16 + self.source[start..byte].encode_utf16().count()
    }
}

#[cfg(test)]
mod tests {
    use super::Utf16Offsets;

    #[test]
    fn matches_direct_count_at_every_char() {
        let source = "Привет 👋🏽 **мир** e\u{301} ascii\n".repeat(60);
        let offsets = Utf16Offsets::new(&source);
        for (byte, _) in source.char_indices() {
            assert_eq!(offsets.at(byte), source[..byte].encode_utf16().count());
        }
        assert_eq!(offsets.at(source.len()), source.encode_utf16().count());
    }

    #[test]
    fn handles_empty_text() {
        assert_eq!(Utf16Offsets::new("").at(0), 0);
    }
}
