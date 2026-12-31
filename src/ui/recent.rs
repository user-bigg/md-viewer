use std::path::{Path, PathBuf};

use objc2_foundation::{NSArray, NSString, NSUserDefaults, ns_string};

const MOST: usize = 20;

pub fn paths() -> Vec<PathBuf> {
    let known = NSUserDefaults::standardUserDefaults().stringArrayForKey(ns_string!("Recent"));
    let known = known.iter().flatten();
    known.map(|path| PathBuf::from(path.to_string())).collect()
}

pub fn note(path: &Path) {
    let mut known = paths();
    if known.first().is_some_and(|first| first == path) {
        return;
    }
    known.retain(|known| known != path);
    known.insert(0, path.to_owned());
    keep(known);
}

pub fn rename(old: &Path, new: &Path) {
    let mut known = paths();
    known.retain(|known| known != new);
    for path in known.iter_mut().filter(|known| **known == old) {
        new.clone_into(path);
    }
    keep(known);
}

fn keep(mut known: Vec<PathBuf>) {
    known.truncate(MOST);
    let known: Vec<_> = known
        .iter()
        .filter_map(|path| Some(NSString::from_str(path.to_str()?)))
        .collect();
    let known = NSArray::from_retained_slice(&known);
    unsafe { NSUserDefaults::standardUserDefaults().setObject_forKey(Some(&known), ns_string!("Recent")) };
}
