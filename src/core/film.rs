use std::{
    fs::File,
    io::{BufReader, Read},
    num::NonZeroU64,
    path::{Path, PathBuf},
};

use gif::{ColorOutput, DecodeOptions, Decoder, DisposalMethod, MemoryLimit, Repeat};

const PIXEL: usize = 4;
const DELAY_UNIT: f64 = 0.01;
const SHORTEST_DELAY: u16 = 2;
const USUAL_DELAY: u16 = 10;

pub fn is_film(path: &Path) -> bool {
    let mut start = [0; 4];
    File::open(path).is_ok_and(|mut file| file.read_exact(&mut start).is_ok() && &start == b"GIF8")
}

pub struct Tape {
    path: PathBuf,
    most_pixels: usize,
    decoder: Option<Decoder<BufReader<File>>>,
    width: usize,
    height: usize,
    pixels: Vec<u8>,
    after: After,
    index: usize,
    rounds: usize,
    is_over: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub index: usize,
    pub delay: f64,
}

#[derive(Clone, Copy)]
struct Area {
    left: usize,
    top: usize,
    width: usize,
    height: usize,
}

enum After {
    Keep,
    Clear(Area),
    Restore(Area, Vec<u8>),
}

impl Tape {
    pub fn new(path: &Path, most_pixels: usize) -> Self {
        Self {
            path: path.to_owned(),
            most_pixels,
            decoder: None,
            width: 0,
            height: 0,
            pixels: Vec::new(),
            after: After::Keep,
            index: 0,
            rounds: 0,
            is_over: false,
        }
    }

    pub fn size(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    pub fn pixels(&mut self) -> &mut [u8] {
        &mut self.pixels
    }

    pub fn turn(&mut self) -> Option<Frame> {
        if self.is_over {
            return None;
        }
        let mut frame = self.read();
        if frame.is_none() && self.has_another_round() {
            self.rounds += 1;
            self.decoder = None;
            frame = self.read();
        }
        self.is_over = frame.is_none();
        if self.is_over {
            self.decoder = None;
        }
        frame
    }

    fn has_another_round(&self) -> bool {
        let repeat = self.decoder.as_ref().map(Decoder::repeat);
        self.index > 1
            && match repeat {
                Some(Repeat::Infinite) => true,
                Some(Repeat::Finite(times)) => self.rounds < usize::from(times),
                None => false,
            }
    }

    fn rewind(&mut self) -> Option<()> {
        let mut options = DecodeOptions::new();
        options.set_color_output(ColorOutput::RGBA);
        let most_bytes = NonZeroU64::new((self.most_pixels * PIXEL) as u64)?;
        options.set_memory_limit(MemoryLimit::Bytes(most_bytes));
        let decoder = options
            .read_info(BufReader::new(File::open(&self.path).ok()?))
            .ok()?;
        self.width = decoder.width().into();
        self.height = decoder.height().into();
        if self.width * self.height > self.most_pixels {
            return None;
        }
        self.pixels.clear();
        self.pixels.resize(self.width * self.height * PIXEL, 0);
        self.after = After::Keep;
        self.index = 0;
        self.decoder = Some(decoder);
        Some(())
    }

    fn read(&mut self) -> Option<Frame> {
        if self.decoder.is_none() {
            self.rewind()?;
        }
        let frame = self.decoder.as_mut()?.read_next_frame().ok()??;
        let (left, top) = (usize::from(frame.left), usize::from(frame.top));
        let area = Area {
            left: left.min(self.width),
            top: top.min(self.height),
            width: usize::from(frame.width).min(self.width.saturating_sub(left)),
            height: usize::from(frame.height).min(self.height.saturating_sub(top)),
        };
        match std::mem::replace(&mut self.after, After::Keep) {
            After::Keep => {}
            After::Clear(old) => {
                for row in rows(old, self.width) {
                    self.pixels[row].fill(0);
                }
            }
            After::Restore(old, saved) => {
                for (row, saved) in rows(old, self.width).zip(saved.chunks_exact((old.width * PIXEL).max(1)))
                {
                    self.pixels[row].copy_from_slice(saved);
                }
            }
        }
        self.after = match frame.dispose {
            DisposalMethod::Any | DisposalMethod::Keep => After::Keep,
            DisposalMethod::Background => After::Clear(area),
            DisposalMethod::Previous => {
                let saved = rows(area, self.width).flat_map(|row| self.pixels[row].iter().copied());
                After::Restore(area, saved.collect())
            }
        };
        let line = (usize::from(frame.width) * PIXEL).max(1);
        for (row, drawn) in rows(area, self.width).zip(frame.buffer.chunks_exact(line)) {
            let (old, _) = self.pixels[row].as_chunks_mut::<PIXEL>();
            for (old, new) in old.iter_mut().zip(drawn.as_chunks::<PIXEL>().0) {
                if new[3] != 0 {
                    old.copy_from_slice(new);
                }
            }
        }
        let delay = match frame.delay {
            delay if delay < SHORTEST_DELAY => USUAL_DELAY,
            delay => delay,
        };
        let index = self.index;
        self.index += 1;
        Some(Frame {
            index,
            delay: f64::from(delay) * DELAY_UNIT,
        })
    }
}

fn rows(area: Area, width: usize) -> impl Iterator<Item = std::ops::Range<usize>> {
    (area.top..area.top + area.height).map(move |row| {
        let start = (row * width + area.left) * PIXEL;
        start..start + area.width * PIXEL
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    const RED: u8 = 0;
    const BLUE: u8 = 1;
    const CLEAR: u8 = 2;

    fn tape(name: &str, repeat: Option<Repeat>, frames: &[(u16, u16, &[u8], DisposalMethod)]) -> Tape {
        let path = std::env::temp_dir().join(format!("mdv-{name}-{}.gif", std::process::id()));
        let colors = [255, 0, 0, 0, 0, 255, 0, 0, 0];
        let mut encoder = gif::Encoder::new(File::create(&path).unwrap(), 3, 1, &colors).unwrap();
        if let Some(repeat) = repeat {
            encoder.set_repeat(repeat).unwrap();
        }
        for (left, delay, pixels, dispose) in frames {
            let mut frame =
                gif::Frame::from_indexed_pixels(pixels.len() as u16, 1, pixels.to_vec(), Some(CLEAR));
            (frame.left, frame.delay, frame.dispose) = (*left, *delay, *dispose);
            encoder.write_frame(&frame).unwrap();
        }
        drop(encoder);
        assert!(is_film(&path));
        Tape::new(&path, 100)
    }

    fn shown(tape: &mut Tape) -> String {
        if tape.turn().is_none() {
            return "end".to_owned();
        }
        let name = |pixel: &[u8]| match pixel {
            [255, 0, 0, 255] => 'r',
            [0, 0, 255, 255] => 'b',
            [0, 0, 0, 0] => '.',
            _ => '?',
        };
        tape.pixels()
            .as_chunks::<PIXEL>()
            .0
            .iter()
            .map(|pixel| name(pixel))
            .collect()
    }

    #[test]
    fn frames_build_on_each_other() {
        let whole = [RED, RED, RED];
        let mut tape = tape(
            "layers",
            Some(Repeat::Infinite),
            &[
                (0, 5, &whole, DisposalMethod::Keep),
                (1, 5, &[BLUE], DisposalMethod::Previous),
                (0, 5, &[BLUE, CLEAR], DisposalMethod::Background),
                (2, 5, &[BLUE], DisposalMethod::Keep),
            ],
        );
        let seen: Vec<_> = (0..5).map(|_| shown(&mut tape)).collect();
        assert_eq!(seen, ["rrr", "rbr", "brr", "..b", "rrr"]);
        fs::remove_file(&tape.path).unwrap();
        while shown(&mut tape) != "end" {}
        assert_eq!(tape.turn(), None, "a film that is gone ends");
    }

    #[test]
    fn plays_as_often_as_the_file_says() {
        let frames: [(u16, u16, &[u8], _); 2] = [
            (0, 0, &[RED], DisposalMethod::Keep),
            (0, 50, &[BLUE], DisposalMethod::Keep),
        ];
        for (name, repeat, count) in [("once", None, 2), ("thrice", Some(Repeat::Finite(2)), 6)] {
            let mut tape = tape(name, repeat, &frames);
            let turns: Vec<_> = std::iter::from_fn(|| tape.turn()).collect();
            assert_eq!(turns.len(), count, "{name}");
            assert_eq!((turns[0].index, turns[0].delay), (0, 0.1));
            assert_eq!((turns[1].index, turns[1].delay), (1, 0.5));
            fs::remove_file(&tape.path).unwrap();
        }
    }

    #[test]
    fn a_frame_may_leave_the_page() {
        let wide = [BLUE; 5];
        let mut tape = tape(
            "wide",
            None,
            &[
                (1, 5, &wide, DisposalMethod::Previous),
                (9, 5, &[RED], DisposalMethod::Background),
            ],
        );
        assert_eq!(shown(&mut tape), ".bb");
        assert_eq!(shown(&mut tape), "...");
        fs::remove_file(&tape.path).unwrap();
    }

    #[test]
    fn refuses_damaged_and_huge_files() {
        let mut huge = tape("huge", None, &[(0, 5, &[RED], DisposalMethod::Keep)]);
        huge.most_pixels = 2;
        assert_eq!(huge.turn(), None);
        let bytes = fs::read(&huge.path).unwrap();
        for length in 4..bytes.len() {
            fs::write(&huge.path, &bytes[..length]).unwrap();
            let mut cut = Tape::new(&huge.path, 100);
            assert!((0..3).filter_map(|_| cut.turn()).count() <= 1);
        }
        fs::remove_file(&huge.path).unwrap();
    }
}
