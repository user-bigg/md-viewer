use objc2::{MainThreadMarker, rc::Retained, runtime::AnyObject};
use objc2_app_kit::{
    NSAboutPanelOptionCredits, NSAboutPanelOptionVersion, NSApplication, NSColor, NSFont,
    NSFontAttributeName, NSForegroundColorAttributeName, NSLinkAttributeName, NSMutableParagraphStyle,
    NSParagraphStyleAttributeName, NSTextAlignment,
};
use objc2_foundation::{NSDictionary, NSMutableAttributedString, NSRange, NSString, NSURL, ns_string};

use super::theme;

const PAGE: &str = env!("CARGO_PKG_REPOSITORY");
const SUMMARY: &str = "A small Markdown viewer and editor";
const UPDATES: &str = "No auto-updates, so check back here";

pub fn show(mtm: MainThreadMarker) {
    let version = ns_string!("");
    let credits = credits();
    let keys = unsafe { [NSAboutPanelOptionVersion, NSAboutPanelOptionCredits] };
    let values: [&AnyObject; 2] = [version.as_ref(), credits.as_ref()];
    let options = NSDictionary::from_slices(&keys, &values);
    unsafe { NSApplication::sharedApplication(mtm).orderFrontStandardAboutPanelWithOptions(&options) };
}

fn credits() -> Retained<NSMutableAttributedString> {
    let address = PAGE.trim_start_matches("https://");
    let before = NSString::from_str(&format!("{SUMMARY}\n\n"));
    let whole = NSString::from_str(&format!("{SUMMARY}\n\n{address}\n{UPDATES}"));
    let text = NSMutableAttributedString::from_nsstring(&whole);
    let paragraph = NSMutableParagraphStyle::new();
    paragraph.setAlignment(NSTextAlignment::Center);
    let (font, color) = (
        NSFont::systemFontOfSize(theme::ABOUT_FONT),
        NSColor::secondaryLabelColor(),
    );
    let all = NSRange::new(0, whole.length());
    let link = NSRange::new(before.length(), NSString::from_str(address).length());
    unsafe {
        text.addAttribute_value_range(NSFontAttributeName, &font, all);
        text.addAttribute_value_range(NSForegroundColorAttributeName, &color, all);
        text.addAttribute_value_range(NSParagraphStyleAttributeName, &paragraph, all);
        if let Some(url) = NSURL::URLWithString(&NSString::from_str(PAGE)) {
            text.addAttribute_value_range(NSLinkAttributeName, &url, link);
        }
    }
    text
}
