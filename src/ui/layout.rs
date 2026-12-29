use std::{ptr::NonNull, sync::OnceLock};

use block2::{DynBlock, RcBlock};
use objc2::{
    AnyThread, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, Bool, ProtocolObject},
};
use objc2_app_kit::{
    NSFont, NSFontAttributeName, NSKernAttributeName, NSParagraphStyle, NSParagraphStyleAttributeName,
    NSTextContainer, NSTextContentStorage, NSTextLayoutManager, NSTextLayoutManagerSegmentOptions,
    NSTextLayoutManagerSegmentType, NSTextLineFragment, NSTextLocation, NSTextRange,
    NSTextSelectionDataSource, NSTextStorageObserving,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSAttributedString, NSDictionary, NSNumber, NSRange, NSString};

use super::{fragment::Fragment, tables::is_right_to_left};

type Location = ProtocolObject<dyn NSTextLocation>;
type SegmentBlock<'a> =
    DynBlock<dyn Fn(*mut NSTextRange, CGRect, f64, NonNull<NSTextContainer>) -> Bool + 'a>;
type CaretBlock<'a> = DynBlock<dyn Fn(f64, NonNull<Location>, Bool, NonNull<Bool>) + 'a>;

const PROBE_KERN: f64 = 64.0;
const NARROWEST_SELECTION: f64 = 1.0;

define_class!(
    #[unsafe(super(NSTextLayoutManager))]
    #[name = "MDVLayout"]
    pub struct Layout;

    impl Layout {
        #[unsafe(method(enumerateTextSegmentsInRange:type:options:usingBlock:))]
        fn enumerate_segments(
            &self,
            range: &NSTextRange,
            kind: NSTextLayoutManagerSegmentType,
            options: NSTextLayoutManagerSegmentOptions,
            block: &SegmentBlock<'_>,
        ) {
            let start = self.place(&range.location());
            let end = self.place(&range.endLocation());
            let is_selection = kind == NSTextLayoutManagerSegmentType::Selection;
            let fitted = RcBlock::new(
                |part: *mut NSTextRange, frame: CGRect, baseline: f64, container: NonNull<NSTextContainer>| {
                    let mut left = frame.origin.x;
                    let mut right = left + frame.size.width;
                    if let Some(start) = start.as_ref().filter(|start| start.is_at(left, &frame)) {
                        left += start.shift;
                    }
                    if let Some(end) = end.as_ref().filter(|end| end.is_at(right, &frame)) {
                        right += end.shift;
                    } else if let Some(end) = self.line_end(&frame).filter(|end| end.is_at(right, &frame)) {
                        right += end.shift;
                    }
                    if is_selection
                        && frame.size.width > 0.0
                        && let Some((first, last)) = self.text_edges(&frame)
                    {
                        left = left.max(first);
                        right = right.min(last);
                    }
                    let width = right - left;
                    let mut frame = frame;
                    frame.origin.x = left;
                    frame.size.width = if is_selection && width < NARROWEST_SELECTION {
                        0.0
                    } else {
                        width.max(0.0)
                    };
                    block.call((part, frame, baseline, container))
                },
            );
            let _: () = unsafe {
                msg_send![
                    super(self),
                    enumerateTextSegmentsInRange: range,
                    type: kind,
                    options: options,
                    usingBlock: &*fitted
                ]
            };
        }

        #[unsafe(method(enumerateCaretOffsetsInLineFragmentAtLocation:usingBlock:))]
        fn enumerate_carets(&self, location: &Location, block: &CaretBlock<'_>) {
            let line = self.line_at(location);
            let line = line.map(|(line, frame, start)| (line.attributedString().string(), line, frame, start));
            let line = line.filter(|(text, ..)| !has_right_to_left(text));
            let position = |place: &Location, is_leading: bool| {
                let (text, line, frame, start) = line.as_ref()?;
                let index = usize::try_from(self.offsetFromLocation_toLocation(start, place)).ok()?;
                if index >= text.length() {
                    return None;
                }
                let index = match is_leading {
                    true => index,
                    false => text.rangeOfComposedCharacterSequenceAtIndex(index).end(),
                };
                let has_shift = caret_shift(line, index) != 0.0;
                has_shift.then(|| frame.origin.x + line.typographicBounds().origin.x + edge(line, index))
            };
            let fitted = RcBlock::new(
                |offset: f64, place: NonNull<Location>, is_leading: Bool, stop: NonNull<Bool>| {
                    let fitted = position(unsafe { place.as_ref() }, is_leading.as_bool());
                    block.call((fitted.unwrap_or(offset), place, is_leading, stop));
                },
            );
            let _: () = unsafe {
                msg_send![
                    super(self),
                    enumerateCaretOffsetsInLineFragmentAtLocation: location,
                    usingBlock: &*fitted
                ]
            };
        }
    }
);

struct Place {
    x: f64,
    top: f64,
    bottom: f64,
    shift: f64,
}

impl Place {
    fn is_at(&self, x: f64, frame: &CGRect) -> bool {
        let middle = frame.origin.y + frame.size.height / 2.0;
        (self.x - x).abs() < 0.5 && (self.top..self.bottom).contains(&middle)
    }
}

impl Layout {
    pub fn new() -> Retained<Self> {
        unsafe { msg_send![super(Self::alloc().set_ivars(())), init] }
    }

    fn line_at(
        &self,
        location: &Location,
    ) -> Option<(Retained<NSTextLineFragment>, CGRect, Retained<Location>)> {
        let fragment = self.textLayoutFragmentForLocation(location)?;
        let start = fragment.rangeInElement().location();
        let index = usize::try_from(self.offsetFromLocation_toLocation(&start, location)).ok()?;
        let frame = fragment.layoutFragmentFrame();
        let lines = fragment.downcast::<Fragment>().ok()?.lines()?;
        let line = lines
            .iter()
            .filter(|line| line.characterRange().location <= index)
            .last()?;
        Some((line, frame, start))
    }

    fn place(&self, location: &Location) -> Option<Place> {
        let (line, frame, start) = self.line_at(location)?;
        let index = usize::try_from(self.offsetFromLocation_toLocation(&start, location)).ok()?;
        place_in(&line, &frame, index)
    }

    fn line_end(&self, frame: &CGRect) -> Option<Place> {
        let middle = frame.origin.y + frame.size.height / 2.0;
        let fragment = self.textLayoutFragmentForPosition(CGPoint::new(frame.origin.x, middle))?;
        let whole = fragment.layoutFragmentFrame();
        let lines = fragment.downcast::<Fragment>().ok()?.lines()?;
        let is_above = |line: &Retained<NSTextLineFragment>| {
            whole.origin.y + line.typographicBounds().origin.y <= middle
        };
        let line = lines.iter().filter(is_above).last()?;
        let text = line.attributedString().string();
        let range = line.characterRange();
        let is_break = |index: usize| matches!(text.characterAtIndex(index), 0x0A | 0x0D | 0x2029);
        let mut end = range.end();
        while end > range.location && is_break(end - 1) {
            end -= 1;
        }
        place_in(&line, &whole, end)
    }

    fn text_edges(&self, frame: &CGRect) -> Option<(f64, f64)> {
        let middle = frame.origin.y + frame.size.height / 2.0;
        let fragment = self.textLayoutFragmentForPosition(CGPoint::new(frame.origin.x, middle))?;
        let top = fragment.layoutFragmentFrame().origin.y;
        let fragment = fragment.downcast::<Fragment>().ok()?;
        let line = fragment.lines()?.firstObject()?;
        let first = line.typographicBounds();
        let is_first = middle < top + first.origin.y + first.size.height;
        let text = line.attributedString();
        let key = unsafe { NSParagraphStyleAttributeName };
        let style = attribute(&text, key, 0)?.downcast::<NSParagraphStyle>().ok()?;
        let left = match is_first {
            true => style.firstLineHeadIndent().min(style.headIndent()),
            false => style.headIndent(),
        };
        let tail = style.tailIndent();
        let right = match tail > 0.0 {
            true => tail,
            false => self.textContainer()?.size().width + tail,
        };
        let decoration = fragment.decoration();
        let table = decoration.and_then(|decoration| decoration.details().look.table);
        Some(match table {
            Some(table) if table.live.is_none() => (
                style.headIndent(),
                (style.headIndent() + f64::from(table.width)).min(right),
            ),
            _ => (left, right),
        })
    }
}

fn place_in(line: &NSTextLineFragment, frame: &CGRect, index: usize) -> Option<Place> {
    let shift = caret_shift(line, index);
    if shift == 0.0 || has_right_to_left(&line.attributedString().string()) {
        return None;
    }
    let bounds = line.typographicBounds();
    let top = frame.origin.y + bounds.origin.y;
    Some(Place {
        x: frame.origin.x + bounds.origin.x + line.locationForCharacterAtIndex(index as isize).x,
        top,
        bottom: top + bounds.size.height,
        shift,
    })
}

pub fn edge(line: &NSTextLineFragment, index: usize) -> f64 {
    line.locationForCharacterAtIndex(index as isize).x + caret_shift(line, index)
}

pub fn has_right_to_left(text: &NSString) -> bool {
    let mut units = vec![0u16; text.length()];
    if let Some(buffer) = NonNull::new(units.as_mut_ptr()) {
        unsafe { text.getCharacters_range(buffer, NSRange::new(0, units.len())) };
    }
    units.iter().any(is_right_to_left)
}

fn caret_shift(line: &NSTextLineFragment, index: usize) -> f64 {
    let range = line.characterRange();
    if index <= range.location || index > range.end() {
        return 0.0;
    }
    let text = line.attributedString();
    let Some(kern) = attribute(&text, unsafe { NSKernAttributeName }, index - 1)
        .and_then(|kern| kern.downcast::<NSNumber>().ok())
    else {
        return 0.0;
    };
    let is_end =
        index == range.end() || matches!(text.string().characterAtIndex(index), 0x0A | 0x0D | 0x2029);
    let (inside, at_end) = kern_shares();
    kern.doubleValue() * (1.0 - if is_end { at_end } else { inside })
}

fn attribute(text: &NSAttributedString, key: &NSString, index: usize) -> Option<Retained<AnyObject>> {
    if index >= text.length() {
        return None;
    }
    unsafe { text.attribute_atIndex_effectiveRange(key, index, std::ptr::null_mut()) }
}

fn kern_shares() -> (f64, f64) {
    static SHARES: OnceLock<(f64, f64)> = OnceLock::new();
    *SHARES.get_or_init(|| {
        let share = |text: &str| {
            let [plain, kerned] = [0.0, PROBE_KERN].map(|kern| {
                let font = NSFont::systemFontOfSize(16.0);
                let kern = NSNumber::new_f64(kern);
                let keys = unsafe { [NSFontAttributeName, NSKernAttributeName] };
                let values: [&AnyObject; 2] = [font.as_ref(), kern.as_ref()];
                let attributes = NSDictionary::from_slices(&keys, &values);
                let text = unsafe {
                    NSAttributedString::initWithString_attributes(
                        NSAttributedString::alloc(),
                        &NSString::from_str(text),
                        Some(&attributes),
                    )
                };
                second_letter(&text).unwrap_or(0.0)
            });
            ((kerned - plain) / PROBE_KERN).clamp(0.0, 1.0)
        };
        (share("ab"), share("a\n"))
    })
}

fn second_letter(text: &NSAttributedString) -> Option<f64> {
    let content = NSTextContentStorage::new();
    let layout = NSTextLayoutManager::new();
    let size = CGSize::new(1_000.0, f64::MAX);
    let container = NSTextContainer::initWithSize(NSTextContainer::alloc(), size);
    layout.setTextContainer(Some(&container));
    content.addTextLayoutManager(&layout);
    content.textStorage()?.setAttributedString(text);
    let document = layout.documentRange();
    layout.ensureLayoutForRange(&document);
    let fragment = layout.textLayoutFragmentForLocation(&document.location())?;
    let line = fragment.textLineFragments().firstObject()?;
    Some(line.locationForCharacterAtIndex(1).x)
}
