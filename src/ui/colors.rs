use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2_app_kit::{NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSColor};
use objc2_foundation::NSArray;

use crate::core::highlight::Token;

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

pub fn sidebar() -> Retained<NSColor> {
    dynamic(hex(0xF6F6F6), hex(0x252525))
}

pub fn palette() -> Retained<NSColor> {
    dynamic(hex(0xF4F4F4), hex(0x2A2A2A))
}

pub fn chosen() -> Retained<NSColor> {
    dynamic(color([0.0; 3], 0.08), color([1.0; 3], 0.1))
}

pub fn shown(is_current: bool) -> Retained<NSColor> {
    let (light, dark) = if is_current { (0.14, 0.2) } else { (0.07, 0.1) };
    dynamic(color([0.0; 3], light), color([1.0; 3], dark))
}

pub fn brightest() -> Retained<NSColor> {
    dynamic(color([0.0; 3], 1.0), color([1.0; 3], 1.0))
}

pub fn hovered() -> Retained<NSColor> {
    dynamic(color([0.0; 3], 0.05), color([1.0; 3], 0.07))
}

pub fn changed() -> Retained<NSColor> {
    hex(0x97BA2C)
}

pub fn lost() -> Retained<NSColor> {
    hex(0xDB6E5C)
}

pub fn difference(is_past: bool) -> Retained<NSColor> {
    let color = if is_past { lost() } else { changed() };
    dynamic(
        color.colorWithAlphaComponent(0.28),
        color.colorWithAlphaComponent(0.36),
    )
}

pub fn edge() -> Retained<NSColor> {
    dynamic(color([0.0; 3], 0.16), color([1.0; 3], 0.14))
}

pub fn token(token: Token) -> Retained<NSColor> {
    let (light, dark) = match token {
        Token::Comment => (0x59636E, 0x9198A1),
        Token::String => (0x0A3069, 0xA5D6FF),
        Token::Number => (0x0550AE, 0x79C0FF),
        Token::Keyword => (0xCF222E, 0xFF7B72),
        Token::Type => (0x953800, 0xFFA657),
        Token::Function => (0x6639BA, 0xD2A8FF),
        Token::Key | Token::Added => (0x116329, 0x7EE787),
        Token::Removed => (0xA40E26, 0xFF7B72),
    };
    dynamic(hex(light), hex(dark))
}

pub fn selection(is_active: bool) -> Retained<NSColor> {
    match is_active {
        true => NSColor::selectedTextBackgroundColor(),
        false => NSColor::unemphasizedSelectedTextBackgroundColor(),
    }
}

fn hex(value: u32) -> Retained<NSColor> {
    let part = |shift: u32| f64::from(value >> shift & 0xFF) / 255.0;
    color([part(16), part(8), part(0)], 1.0)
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
