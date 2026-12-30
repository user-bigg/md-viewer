#![allow(dead_code)]

use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    process::exit,
    time::{Duration, Instant},
};

use objc2_foundation::{NSDate, NSRunLoop};

const LONGEST_WAIT: Duration = Duration::from_secs(10);
const MOST_ATTEMPTS: usize = 8;
const LONGEST_DOUBT: Duration = Duration::from_secs(5);
const MOST_GROWTH: f64 = 10.0;

pub fn wait(what: &str, is_done: impl Fn() -> bool) {
    let started = Instant::now();
    while !is_done() {
        assert!(started.elapsed() < LONGEST_WAIT, "waited too long for {what}");
        let soon = NSDate::dateWithTimeIntervalSinceNow(0.005);
        NSRunLoop::currentRunLoop().runUntilDate(&soon);
    }
}

pub fn grows_evenly(small: usize, time: impl Fn(usize) -> Duration) {
    let (mut quick, mut slow) = (Duration::MAX, Duration::MAX);
    for _ in 0..MOST_ATTEMPTS {
        quick = quick.min(time(small));
        slow = slow.min(time(small * 4));
        if slow.as_secs_f64() < quick.as_secs_f64() * MOST_GROWTH {
            return;
        }
        if slow > LONGEST_DOUBT {
            break;
        }
    }
    panic!("four times the text takes {slow:?} instead of {quick:?}");
}

pub struct Cases {
    wanted: Option<String>,
    failed: Vec<&'static str>,
    count: usize,
}

impl Cases {
    pub fn new() -> Self {
        let wanted = std::env::args().skip(1).find(|word| !word.starts_with('-'));
        Self {
            wanted,
            failed: Vec::new(),
            count: 0,
        }
    }

    pub fn run(&mut self, name: &'static str, case: impl FnOnce()) {
        if self.wanted.as_ref().is_some_and(|wanted| !name.contains(wanted)) {
            return;
        }
        self.count += 1;
        if catch_unwind(AssertUnwindSafe(case)).is_err() {
            eprintln!("FAILED: {name}");
            self.failed.push(name);
        }
    }

    pub fn finish(self, suite: &str) {
        if !self.failed.is_empty() {
            eprintln!("{suite} test failed: {}", self.failed.join(", "));
            exit(1);
        }
        println!("{suite} test passed: {} cases", self.count);
    }
}
