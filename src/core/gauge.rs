#[derive(Debug, Default)]
pub struct Gauge {
    starts: Vec<usize>,
    tops: Vec<f64>,
    total: f64,
}

impl Gauge {
    pub fn add(&mut self, start: usize, height: f64) {
        self.starts.push(start);
        self.tops.push(self.total);
        self.total += height;
    }

    pub fn total(&self) -> f64 {
        self.total
    }

    pub fn height_at(&self, place: usize, share: f64) -> f64 {
        let index = self.starts.partition_point(|start| *start <= place);
        match index.checked_sub(1) {
            Some(line) => self.tops[line] + self.line_height(line) * share.clamp(0.0, 1.0),
            None => 0.0,
        }
    }

    pub fn place_at(&self, height: f64) -> (usize, f64) {
        let index = self.tops.partition_point(|top| *top <= height);
        let Some(line) = index.checked_sub(1) else {
            return (0, 0.0);
        };
        let inside = (height - self.tops[line]) / self.line_height(line).max(1.0);
        (self.starts[line], inside.clamp(0.0, 1.0))
    }

    fn line_height(&self, line: usize) -> f64 {
        self.tops.get(line + 1).copied().unwrap_or(self.total) - self.tops[line]
    }
}

pub fn rows(letters: usize, letter: f64, room: f64) -> f64 {
    (letters as f64 * letter / room.max(letter)).ceil().max(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_heights_and_places() {
        let mut gauge = Gauge::default();
        for (start, height) in [(0, 24.0), (10, 72.0), (50, 12.0)] {
            gauge.add(start, height);
        }
        assert_eq!(gauge.total(), 108.0);
        assert_eq!(gauge.height_at(0, 0.0), 0.0);
        assert_eq!(gauge.height_at(10, 0.5), 60.0);
        assert_eq!(gauge.height_at(30, 0.0), 24.0, "any place in a line is its start");
        assert_eq!(gauge.height_at(999, 1.0), 108.0);
        for (place, share) in [(0, 0.5), (10, 0.25), (50, 0.5)] {
            assert_eq!(gauge.place_at(gauge.height_at(place, share)), (place, share));
        }
        assert_eq!(gauge.place_at(1_000.0), (50, 1.0));
        assert_eq!(Gauge::default().place_at(5.0), (0, 0.0));
        assert_eq!(Gauge::default().height_at(5, 0.5), 0.0);
    }

    #[test]
    fn counts_rows() {
        assert_eq!(rows(0, 8.0, 640.0), 1.0);
        assert_eq!(rows(80, 8.0, 640.0), 1.0);
        assert_eq!(rows(81, 8.0, 640.0), 2.0);
        assert_eq!(rows(5, 8.0, 0.0), 5.0, "an empty column does not divide by zero");
    }
}
