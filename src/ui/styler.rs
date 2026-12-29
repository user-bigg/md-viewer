use std::collections::HashMap;

use objc2::{rc::Retained, runtime::AnyObject};
use objc2_app_kit::{
    NSBackgroundColorAttributeName, NSColor, NSFont, NSFontAttributeName, NSFontDescriptorSymbolicTraits,
    NSFontWeightRegular, NSFontWeightSemibold, NSForegroundColorAttributeName, NSMutableParagraphStyle,
    NSParagraphStyleAttributeName, NSStrikethroughStyleAttributeName, NSStringDrawing, NSTextStorage,
};
use objc2_foundation::{NSDictionary, NSNumber, NSRange, NSString};

use super::theme;
use crate::core::style::{Run, Style, Visibility};

pub type Attributes = NSDictionary<NSString, AnyObject>;

#[derive(Default)]
pub struct Styler {
    cache: HashMap<Style, Retained<Attributes>>,
}

impl Styler {
    pub fn apply(&mut self, storage: &NSTextStorage, start: usize, runs: &[Run]) {
        for (range, style) in runs {
            let range = NSRange::new(start + range.start, range.len());
            unsafe { storage.setAttributes_range(Some(self.attributes(*style)), range) };
        }
    }

    pub fn attributes(&mut self, style: Style) -> &Attributes {
        self.cache.entry(style).or_insert_with(|| build(style))
    }
}

fn build(style: Style) -> Retained<Attributes> {
    let font = font(style);
    let color = match style.visibility {
        Visibility::Hidden => NSColor::clearColor(),
        Visibility::Pale => NSColor::tertiaryLabelColor(),
        Visibility::Normal if style.link => NSColor::linkColor(),
        Visibility::Normal => NSColor::labelColor(),
    };
    let paragraph = paragraph(style);
    let mut keys: Vec<&NSString> = unsafe {
        vec![
            NSFontAttributeName,
            NSForegroundColorAttributeName,
            NSParagraphStyleAttributeName,
        ]
    };
    let mut values: Vec<&AnyObject> = vec![font.as_ref(), color.as_ref(), paragraph.as_ref()];

    let background = NSColor::quaternarySystemFillColor();
    if style.code && style.visibility != Visibility::Hidden {
        keys.push(unsafe { NSBackgroundColorAttributeName });
        values.push(background.as_ref());
    }
    let strike = NSNumber::new_isize(1);
    if style.strikethrough {
        keys.push(unsafe { NSStrikethroughStyleAttributeName });
        values.push(strike.as_ref());
    }
    NSDictionary::from_slices(&keys, &values)
}

fn font(style: Style) -> Retained<NSFont> {
    let size = match (style.visibility, style.heading) {
        (Visibility::Hidden, _) => theme::HIDDEN_SIZE,
        (_, level @ 1..) => theme::heading_size(level),
        _ if style.code || style.code_block => theme::CODE_SIZE,
        _ => theme::BODY_SIZE,
    };
    let weight = unsafe {
        if style.bold || style.heading > 0 {
            NSFontWeightSemibold
        } else {
            NSFontWeightRegular
        }
    };
    let font = if style.code || style.code_block {
        NSFont::monospacedSystemFontOfSize_weight(size, weight)
    } else {
        NSFont::systemFontOfSize_weight(size, weight)
    };
    if !style.italic {
        return font;
    }
    let descriptor = font.fontDescriptor();
    let traits = descriptor.symbolicTraits() | NSFontDescriptorSymbolicTraits::TraitItalic;
    NSFont::fontWithDescriptor_size(&descriptor.fontDescriptorWithSymbolicTraits(traits), size)
        .unwrap_or(font)
}

fn paragraph(style: Style) -> Retained<NSMutableParagraphStyle> {
    let paragraph = NSMutableParagraphStyle::new();
    paragraph.setLineHeightMultiple(theme::LINE_HEIGHT_MULTIPLE);
    paragraph.setHeadIndent(theme::GUTTER);
    paragraph.setTailIndent(-theme::GUTTER);
    paragraph.setFirstLineHeadIndent(theme::GUTTER - marker_width(style));
    if style.heading > 0 {
        paragraph.setParagraphSpacingBefore(theme::HEADING_SPACE_ABOVE);
    }
    paragraph
}

fn marker_width(style: Style) -> f64 {
    if style.hanging_hashes == 0 {
        return 0.0;
    }
    let plain = Style {
        heading: style.heading,
        ..Style::default()
    };
    let font = font(plain);
    let marker = format!("{} ", "#".repeat(style.hanging_hashes.into()));
    let attributes: Retained<Attributes> =
        NSDictionary::from_slices(&[unsafe { NSFontAttributeName }], &[font.as_ref()]);
    unsafe { NSString::from_str(&marker).sizeWithAttributes(Some(&attributes)) }.width
}
