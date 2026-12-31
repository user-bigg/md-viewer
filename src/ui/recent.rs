use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
};

use objc2_foundation::{NSArray, NSString, NSUserDefaults, ns_string};

const MOST: usize = 20;

thread_local! {
    static IS_KEPT: Cell<bool> = const { Cell::new(false) };
    static KNOWN: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
}

pub fn set_kept(is_kept: bool) {
    let was_kept = IS_KEPT.get();
    let known = paths();
    IS_KEPT.set(is_kept);
    if is_kept && !was_kept {
        let mut all = known;
        all.extend(
            written()
                .into_iter()
                .filter(|path| !all.contains(path))
                .collect::<Vec<_>>(),
        );
        keep(all);
    } else if !is_kept {
        KNOWN.set(known);
        forget_written();
    }
}

pub fn forget_written() {
    if IS_KEPT.get() {
        return;
    }
    let defaults = NSUserDefaults::standardUserDefaults();
    for key in ["Recent", "NSNavLastRootDirectory", "NSOSPLastRootDirectory"] {
        defaults.removeObjectForKey(&NSString::from_str(key));
    }
}

pub fn paths() -> Vec<PathBuf> {
    match IS_KEPT.get() {
        true => written(),
        false => KNOWN.with_borrow(Vec::clone),
    }
}

fn written() -> Vec<PathBuf> {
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
    if !IS_KEPT.get() {
        KNOWN.set(known);
        return;
    }
    let known: Vec<_> = known
        .iter()
        .filter_map(|path| Some(NSString::from_str(path.to_str()?)))
        .collect();
    let known = NSArray::from_retained_slice(&known);
    unsafe { NSUserDefaults::standardUserDefaults().setObject_forKey(Some(&known), ns_string!("Recent")) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_written_unless_asked() {
        let (a, b) = (PathBuf::from("/a.md"), PathBuf::from("/b.md"));
        set_kept(false);
        note(&a);
        assert_eq!((paths(), written()), (vec![a.clone()], vec![]));

        set_kept(true);
        note(&b);
        assert_eq!(written(), [b.clone(), a.clone()]);
        set_kept(true);
        assert_eq!(paths(), [b.clone(), a.clone()]);

        set_kept(false);
        assert_eq!(written(), Vec::<PathBuf>::new(), "the list is erased at once");
        assert_eq!(paths(), [b, a], "but serves until the app ends");
    }
}
