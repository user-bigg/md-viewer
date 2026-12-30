use std::time::{Duration, Instant};

const ATTEMPTS: usize = 8;
const LONGEST_DOUBT: Duration = Duration::from_secs(5);
const MOST_GROWTH: f64 = 10.0;

pub fn grows_evenly<T>(small: usize, build: impl Fn(usize) -> T, work: impl Fn(&T)) {
    let (few, many) = (build(small), build(small * 4));
    let time = |input: &T| -> Duration {
        let started = Instant::now();
        work(input);
        started.elapsed()
    };
    let (mut quick, mut slow) = (Duration::MAX, Duration::MAX);
    for _ in 0..ATTEMPTS {
        quick = quick.min(time(&few));
        slow = slow.min(time(&many));
        if slow.as_secs_f64() < quick.as_secs_f64() * MOST_GROWTH {
            return;
        }
        if slow > LONGEST_DOUBT {
            break;
        }
    }
    panic!("four times the text takes {slow:?} instead of {quick:?}");
}
