use std::path::PathBuf;

use objc2::{ClassType, msg_send, rc::Retained, runtime::AnyObject};
use objc2_app_kit::{NSDragOperation, NSPasteboard, NSPasteboardURLReadingFileURLsOnlyKey};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSURL};

pub fn files_in(info: &AnyObject) -> Option<Vec<PathBuf>> {
    let pasteboard: Retained<NSPasteboard> = unsafe { msg_send![info, draggingPasteboard] };
    files_on(&pasteboard)
}

pub fn files_on(pasteboard: &NSPasteboard) -> Option<Vec<PathBuf>> {
    let classes = NSArray::from_slice(&[NSURL::class()]);
    let only = NSNumber::new_bool(true);
    let keys = [unsafe { NSPasteboardURLReadingFileURLsOnlyKey }];
    let values: [&AnyObject; 1] = [only.as_ref()];
    let options = NSDictionary::from_slices(&keys, &values);
    let found = unsafe { pasteboard.readObjectsForClasses_options(&classes, Some(&options)) };
    let urls = found.filter(|found| found.count() > 0)?.into_iter();
    let paths = urls.filter_map(|url| url.downcast::<NSURL>().ok()?.path());
    let paths = paths.map(|path| PathBuf::from(path.to_string()));
    Some(paths.filter(|path| path.is_file()).collect())
}

pub fn answer(files: &[PathBuf]) -> NSDragOperation {
    match files.is_empty() {
        true => NSDragOperation::None,
        false => NSDragOperation::Copy,
    }
}
