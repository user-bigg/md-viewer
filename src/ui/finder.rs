use std::{
    cell::{Cell, RefCell},
    ops::Range,
    ptr::null_mut,
};

use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::{Retained, Weak},
    runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject},
    sel,
};
use objc2_app_kit::{NSScrollView, NSTextFinder, NSTextFinderAction, NSTextFinderClient, NSTextInputClient};
use objc2_foundation::{NSArray, NSCopying, NSDictionary, NSRange, NSString, NSUInteger, NSValue, ns_string};

use super::editor::Editor;

pub struct Ivars {
    editor: Weak<Editor>,
    finder: Retained<NSTextFinder>,
    matches: RefCell<Vec<NSRange>>,
    text: RefCell<Option<Retained<NSString>>>,
    current: Cell<Option<NSRange>>,
    is_replacing: Cell<bool>,
    is_refresh_planned: Cell<bool>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MDVFinder"]
    #[ivars = Ivars]
    pub struct Finder;

    unsafe impl NSObjectProtocol for Finder {}

    unsafe impl NSTextFinderClient for Finder {
        #[unsafe(method(isSelectable))]
        fn is_selectable(&self) -> bool {
            true
        }

        #[unsafe(method(allowsMultipleSelection))]
        fn allows_multiple_selection(&self) -> bool {
            false
        }

        #[unsafe(method(isEditable))]
        fn is_editable(&self) -> bool {
            self.editor().is_some_and(|editor| editor.isEditable())
        }

        #[unsafe(method_id(string))]
        fn string(&self) -> Retained<NSString> {
            let mut text = self.ivars().text.borrow_mut();
            let copy = || self.editor().map(|editor| editor.string().copy()).unwrap_or_default();
            text.get_or_insert_with(copy).clone()
        }

        #[unsafe(method(firstSelectedRange))]
        fn first_selected_range(&self) -> NSRange {
            let Some(editor) = self.editor() else {
                return NSRange::new(0, 0);
            };
            let selection = editor.selectedRange();
            match editor.shown_range() {
                Some(shown) if selection.end() < shown.location || selection.location > shown.end() => {
                    NSRange::new(shown.location, 0)
                }
                _ => selection,
            }
        }

        #[unsafe(method_id(selectedRanges))]
        fn selected_ranges(&self) -> Retained<NSArray<NSValue>> {
            self.editor()
                .map(|editor| editor.selectedRanges())
                .unwrap_or_default()
        }

        #[unsafe(method(setSelectedRanges:))]
        fn set_selected_ranges(&self, ranges: &NSArray<NSValue>) {
            if let Some(editor) = self.editor() {
                editor.setSelectedRanges(ranges);
            }
        }

        #[unsafe(method(scrollRangeToVisible:))]
        fn scroll_range_to_visible(&self, range: NSRange) {
            self.ivars().current.set(Some(range));
            if let Some(editor) = self.editor() {
                editor.show_found(range);
                editor.redraw();
            }
        }

        #[unsafe(method(shouldReplaceCharactersInRanges:withStrings:))]
        fn should_replace(&self, ranges: &NSArray<NSValue>, strings: &NSArray<NSString>) -> bool {
            let is_allowed = self
                .editor()
                .is_some_and(|editor| editor.shouldChangeTextInRanges_replacementStrings(ranges, Some(strings)));
            self.ivars().is_replacing.set(is_allowed);
            is_allowed
        }

        #[unsafe(method(replaceCharactersInRange:withString:))]
        fn replace(&self, range: NSRange, text: &NSString) {
            let Some(editor) = self.editor() else {
                return;
            };
            let in_cell = editor.text_for_cell(range, &text.to_string());
            let in_cell = in_cell.map(|text| NSString::from_str(&text));
            if let Some(storage) = unsafe { editor.textStorage() } {
                storage.replaceCharactersInRange_withString(range, in_cell.as_deref().unwrap_or(text));
            }
        }

        #[unsafe(method(didReplaceCharacters))]
        fn did_replace(&self) {
            self.ivars().is_replacing.set(false);
            if let Some(editor) = self.editor() {
                editor.didChangeText();
            }
        }
    }

    impl Finder {
        #[unsafe(method(observeValueForKeyPath:ofObject:change:context:))]
        fn observe(
            &self,
            _key: Option<&NSString>,
            _object: Option<&AnyObject>,
            _change: Option<&NSDictionary<NSString, AnyObject>>,
            _context: *mut std::ffi::c_void,
        ) {
            if !self.ivars().is_refresh_planned.replace(true) {
                let none = None::<&AnyObject>;
                let _: () = unsafe {
                    msg_send![self, performSelector: sel!(refresh), withObject: none, afterDelay: 0.0f64]
                };
            }
        }

        #[unsafe(method(refresh))]
        fn refresh(&self) {
            let ivars = self.ivars();
            ivars.is_refresh_planned.set(false);
            let ranges = ivars.finder.incrementalMatchRanges();
            let mut matches: Vec<NSRange> = ranges.iter().filter_map(|value| value.get_range()).collect();
            matches.sort_unstable_by_key(|range| range.location);
            if matches.is_empty() {
                ivars.current.set(None);
            }
            *ivars.matches.borrow_mut() = matches;
            if let Some(editor) = self.editor() {
                editor.redraw();
            }
        }
    }
);

impl Drop for Finder {
    fn drop(&mut self) {
        let finder = &self.ivars().finder;
        let _: () = unsafe { msg_send![&**finder, removeObserver: &*self, forKeyPath: matches_key()] };
        unsafe { finder.setClient(None) };
    }
}

impl Finder {
    pub fn new(mtm: MainThreadMarker, editor: &Editor) -> Retained<Self> {
        let finder = NSTextFinder::new();
        finder.setIncrementalSearchingEnabled(true);
        finder.setIncrementalSearchingShouldDimContentView(false);
        let this = Self::alloc(mtm).set_ivars(Ivars {
            editor: Weak::new(editor),
            finder: finder.clone(),
            matches: RefCell::default(),
            text: RefCell::default(),
            current: Cell::new(None),
            is_replacing: Cell::new(false),
            is_refresh_planned: Cell::new(false),
        });
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        let context = null_mut::<std::ffi::c_void>();
        unsafe {
            finder.setClient(Some(ProtocolObject::from_ref(&*this)));
            let _: () = msg_send![
                &*finder,
                addObserver: &*this,
                forKeyPath: matches_key(),
                options: 0 as NSUInteger,
                context: context
            ];
        }
        this
    }

    pub fn set_container(&self, scroll: &NSScrollView) {
        let container = ProtocolObject::from_ref(scroll);
        unsafe { self.ivars().finder.setFindBarContainer(Some(container)) };
    }

    pub fn perform(&self, action: NSTextFinderAction) {
        self.ivars().finder.performAction(action);
    }

    pub fn text_changes(&self) {
        let ivars = self.ivars();
        if !ivars.is_replacing.get() {
            ivars.finder.noteClientStringWillChange();
        }
        ivars.text.take();
        ivars.matches.borrow_mut().clear();
        ivars.current.set(None);
    }

    pub fn matches_in(&self, range: Range<usize>) -> Vec<(Range<usize>, bool)> {
        let ivars = self.ivars();
        let matches = ivars.matches.borrow();
        let first = matches.partition_point(|found| found.end() <= range.start);
        matches[first..]
            .iter()
            .take_while(|found| found.location < range.end)
            .map(|found| {
                let is_current = ivars.current.get() == Some(*found);
                (found.location..found.end(), is_current)
            })
            .collect()
    }

    fn editor(&self) -> Option<Retained<Editor>> {
        self.ivars().editor.load()
    }
}

fn matches_key() -> &'static NSString {
    ns_string!("incrementalMatchRanges")
}
