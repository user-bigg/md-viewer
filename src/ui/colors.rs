use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2_app_kit::{NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSColor};
use objc2_foundation::NSArray;

const DARK_LINK: [f64; 3] = [0.55, 0.77, 1.0];

pub fn link() -> Retained<NSColor> {
    let choose = RcBlock::new(|appearance: NonNull<NSAppearance>| {
        let names = unsafe { [NSAppearanceNameAqua, NSAppearanceNameDarkAqua] };
        let best =
            unsafe { appearance.as_ref() }.bestMatchFromAppearancesWithNames(&NSArray::from_slice(&names));
        let is_dark = best.is_some_and(|name| *name == *unsafe { NSAppearanceNameDarkAqua });
        let [red, green, blue] = DARK_LINK;
        let color = if is_dark {
            NSColor::colorWithSRGBRed_green_blue_alpha(red, green, blue, 1.0)
        } else {
            NSColor::linkColor()
        };
        NonNull::new(Retained::autorelease_ptr(color)).expect("a color is never null")
    });
    unsafe { NSColor::colorWithName_dynamicProvider(None, &choose) }
}
