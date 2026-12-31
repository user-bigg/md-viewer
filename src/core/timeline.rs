const USUAL_GAP: f64 = 11.0;
const LEAST_GAP: f64 = 5.0;
const FADED_PART: f64 = 0.14;

pub struct Timeline {
    pub count: usize,
    pub current: usize,
    pub width: f64,
    pub held: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Emphasis {
    pub current: f64,
    pub past: f64,
}

impl Timeline {
    fn gap(&self) -> f64 {
        let steps = self.count.saturating_sub(1).max(1) as f64;
        (self.width / steps).clamp(LEAST_GAP, USUAL_GAP)
    }

    fn length(&self) -> f64 {
        self.gap() * self.count.saturating_sub(1) as f64
    }

    pub fn offset(&self) -> f64 {
        if let Some(held) = self.held {
            return held;
        }
        let hidden = self.length() - self.width;
        if hidden <= 0.5 {
            return 0.0;
        }
        (self.current as f64 * self.gap() - self.width / 2.0).clamp(0.0, hidden)
    }

    pub fn place(&self, index: usize) -> Option<(f64, f64)> {
        let x = index as f64 * self.gap() - self.offset();
        if !(-0.5..=self.width + 0.5).contains(&x) {
            return None;
        }
        let faded = self.width * FADED_PART;
        let hidden = (self.length() - self.width).max(0.0);
        let start = if self.offset() > 0.0 {
            (x / faded).min(1.0)
        } else {
            1.0
        };
        let is_cut = self.offset() < hidden - 0.5;
        let end = if is_cut {
            ((self.width - x) / faded).min(1.0)
        } else {
            1.0
        };
        Some((x, start.min(end).max(0.0)))
    }

    pub fn emphasis(index: usize, place: f64) -> Emphasis {
        let ahead = place - index as f64;
        Emphasis {
            current: (1.0 - ahead.abs()).max(0.0),
            past: ((ahead + 1.0) / 2.0).clamp(0.0, 1.0),
        }
    }

    pub fn reaches(&self, x: f64, margin: f64) -> bool {
        let end = (self.length() - self.offset()).min(self.width);
        self.count > 0 && (-margin..=end + margin).contains(&x)
    }

    pub fn nearest(&self, x: f64) -> usize {
        let index = ((x + self.offset()) / self.gap()).round().max(0.0) as usize;
        index.min(self.count.saturating_sub(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spreads_strokes() {
        let few = Timeline {
            count: 20,
            current: 15,
            width: 640.0,
            held: None,
        };
        assert_eq!(few.place(0), Some((0.0, 1.0)));
        assert_eq!(few.place(15), Some((165.0, 1.0)));
        assert_eq!(few.nearest(168.0), 15);
        assert_eq!(few.nearest(-50.0), 0);
        assert_eq!(few.nearest(600.0), 19);
        assert!(few.reaches(-10.0, 10.0) && !few.reaches(-11.0, 10.0));
        assert!(few.reaches(219.0, 10.0) && !few.reaches(220.0, 10.0));
        let one = Timeline {
            count: 1,
            current: 0,
            width: 640.0,
            held: None,
        };
        assert_eq!(one.place(0), Some((0.0, 1.0)));
        assert_eq!(one.nearest(300.0), 0);
    }

    #[test]
    fn emphasis_flows_from_stroke_to_stroke() {
        let at = |index, place| {
            let found = Timeline::emphasis(index, place);
            (found.current, found.past)
        };
        assert_eq!(at(6, 7.0), (0.0, 1.0));
        assert_eq!(at(7, 7.0).0, 1.0);
        assert_eq!(at(8, 7.0), (0.0, 0.0));
        assert_eq!(at(7, 7.25).0, 0.75);
        assert_eq!(at(8, 7.25).0, 0.25);
        assert_eq!(at(3, 7.25), (0.0, 1.0));
    }

    #[test]
    fn keeps_many_versions_around_the_current_one() {
        let hundred = Timeline {
            count: 100,
            current: 99,
            width: 640.0,
            held: None,
        };
        let (last, _) = hundred.place(99).unwrap();
        assert!(
            (last - 640.0).abs() < 0.01,
            "all of them fit when they stand closer"
        );
        let many = Timeline {
            count: 600,
            current: 300,
            width: 640.0,
            held: None,
        };
        assert_eq!(many.place(300), Some((320.0, 1.0)));
        assert_eq!(many.place(0), None);
        assert!(many.place(237).unwrap().1 < 0.1, "the edges fade");
        assert_eq!(many.nearest(320.0), 300);
        assert!(many.reaches(650.0, 10.0) && !many.reaches(651.0, 10.0));
        let newest = Timeline { current: 599, ..many };
        let held = Timeline {
            current: 320,
            held: Some(many.offset()),
            ..many
        };
        assert_eq!(held.nearest(320.0), 300, "the strip stands still under the hand");
        assert_eq!(newest.place(599), Some((640.0, 1.0)), "the end is not faded");
    }
}
