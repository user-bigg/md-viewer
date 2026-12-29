use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2_app_kit::{NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSColor};
use objc2_foundation::NSArray;

const DARK_LINK: [f64; 3] = [0.55, 0.77, 1.0];

const MATCH: [f64; 3] = [1.0, 0.8, 0.0];
const DARK_MATCH: [f64; 3] = [0.68, 0.5, 1.0];

pub fn link() -> Retained<NSColor> {
    dynamic(NSColor::linkColor(), color(DARK_LINK, 1.0))
}

pub fn found(is_current: bool) -> Retained<NSColor> {
    let (light, dark) = if is_current { (0.7, 0.65) } else { (0.3, 0.3) };
    dynamic(color(MATCH, light), color(DARK_MATCH, dark))
}

fn color([red, green, blue]: [f64; 3], alpha: f64) -> Retained<NSColor> {
    NSColor::colorWithSRGBRed_green_blue_alpha(red, green, blue, alpha)
}

fn dynamic(light: Retained<NSColor>, dark: Retained<NSColor>) -> Retained<NSColor> {
    let choose = RcBlock::new(move |appearance: NonNull<NSAppearance>| {
        let names = unsafe { [NSAppearanceNameAqua, NSAppearanceNameDarkAqua] };
        let best =
            unsafe { appearance.as_ref() }.bestMatchFromAppearancesWithNames(&NSArray::from_slice(&names));
        let is_dark = best.is_some_and(|name| *name == *unsafe { NSAppearanceNameDarkAqua });
        let color = if is_dark { dark.clone() } else { light.clone() };
        NonNull::new(Retained::autorelease_ptr(color)).expect("a color is never null")
    });
    unsafe { NSColor::colorWithName_dynamicProvider(None, &choose) }
}
