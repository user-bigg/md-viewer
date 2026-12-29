use std::{
    cell::{Cell, RefCell},
    ops::Range,
};

use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{NSObjectProtocol, ProtocolObject},
};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSColor, NSScrollView, NSTextDelegate, NSTextInputClient, NSTextStorage,
    NSTextStorageDelegate, NSTextStorageEditActions, NSTextView, NSTextViewDelegate,
};
use objc2_foundation::{NSInteger, NSNotification, NSRange, NSRect, NSSize, NSString};

use super::{styler::Styler, theme};
use crate::core::{
    markdown::{self, Block},
    style::{self, Style},
};

#[derive(Default)]
pub struct Ivars {
    state: RefCell<State>,
    stale: Cell<bool>,
}

#[derive(Default)]
struct State {
    blocks: Vec<Block>,
    selection: Option<Range<usize>>,
    styler: Styler,
}

define_class!(
    #[unsafe(super(NSTextView))]
    #[thread_kind = MainThreadOnly]
    #[name = "MDVEditor"]
    #[ivars = Ivars]
    pub struct Editor;

    unsafe impl NSObjectProtocol for Editor {}

    impl Editor {
        #[unsafe(method(setFrameSize:))]
        fn set_frame_size(&self, size: NSSize) {
            let side = ((size.width - theme::COLUMN_WIDTH) / 2.0 - theme::GUTTER).max(0.0);
            let inset = NSSize::new(side.floor(), theme::VERTICAL_INSET);
            if self.textContainerInset() != inset {
                self.setTextContainerInset(inset);
            }
            let _: () = unsafe { msg_send![super(self), setFrameSize: size] };
        }

        #[unsafe(method(becomeFirstResponder))]
        fn become_first_responder(&self) -> bool {
            let accepted: bool = unsafe { msg_send![super(self), becomeFirstResponder] };
            if accepted {
                self.update_selection(Some(self.selectedRange()));
            }
            accepted
        }

        #[unsafe(method(resignFirstResponder))]
        fn resign_first_responder(&self) -> bool {
            let accepted: bool = unsafe { msg_send![super(self), resignFirstResponder] };
            if accepted {
                self.update_selection(None);
            }
            accepted
        }
    }

    unsafe impl NSTextDelegate for Editor {
        #[unsafe(method(textDidChange:))]
        fn text_did_change(&self, _notification: &NSNotification) {
            self.restyle_changes();
        }
    }

    unsafe impl NSTextStorageDelegate for Editor {
        #[unsafe(method(textStorage:didProcessEditing:range:changeInLength:))]
        fn did_process_editing(
            &self,
            _storage: &NSTextStorage,
            mask: NSTextStorageEditActions,
            _range: NSRange,
            _delta: NSInteger,
        ) {
            if mask.contains(NSTextStorageEditActions::EditedCharacters) {
                self.ivars().stale.set(true);
            }
        }
    }

    unsafe impl NSTextViewDelegate for Editor {
        #[unsafe(method(textViewDidChangeSelection:))]
        fn text_view_did_change_selection(&self, _notification: &NSNotification) {
            if self.ivars().state.borrow().selection.is_some() {
                self.update_selection(Some(self.selectedRange()));
            }
        }
    }
);

impl Editor {
    pub fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars::default());
        let editor: Retained<Self> = unsafe { msg_send![super(this), initUsingTextLayoutManager: true] };
        editor.setRichText(false);
        editor.setAllowsUndo(true);
        editor.setVerticallyResizable(true);
        editor.setHorizontallyResizable(false);
        editor.setMinSize(NSSize::new(0.0, frame.size.height));
        editor.setMaxSize(NSSize::new(f64::MAX, f64::MAX));
        editor.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        editor.setBackgroundColor(&NSColor::textBackgroundColor());
        editor.setAutomaticQuoteSubstitutionEnabled(false);
        editor.setAutomaticDashSubstitutionEnabled(false);
        editor.setAutomaticTextReplacementEnabled(false);
        editor.setAutomaticSpellingCorrectionEnabled(false);
        if let Some(container) = unsafe { editor.textContainer() } {
            container.setLineFragmentPadding(0.0);
            container.setWidthTracksTextView(true);
        }
        editor.setFrame(frame);
        editor.setDelegate(Some(ProtocolObject::from_ref(&*editor)));
        if let Some(storage) = unsafe { editor.textStorage() } {
            storage.setDelegate(Some(ProtocolObject::from_ref(&*editor)));
        }
        editor
    }

    pub fn in_scroll_view(&self, mtm: MainThreadMarker, frame: NSRect) -> Retained<NSScrollView> {
        let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), frame);
        scroll.setHasVerticalScroller(true);
        scroll.setAutohidesScrollers(true);
        scroll.setDocumentView(Some(self));
        scroll
    }

    pub fn load(&self, source: &str) {
        self.setString(&NSString::from_str(source));
        self.ivars().state.borrow_mut().blocks.clear();
        self.ivars().stale.set(true);
        self.restyle_changes();
    }

    fn restyle_changes(&self) {
        if self.hasMarkedText() || !self.ivars().stale.replace(false) {
            return;
        }
        let blocks = markdown::parse(&self.string().to_string());
        let mut state = self.ivars().state.borrow_mut();
        let old = std::mem::replace(&mut state.blocks, blocks);
        if state.selection.is_some() {
            state.selection = Some(to_range(self.selectedRange()));
        }
        let changed = changed_blocks(&old, &state.blocks);
        self.restyle(&mut state, changed);
    }

    fn update_selection(&self, selection: Option<NSRange>) {
        if self.hasMarkedText() {
            return;
        }
        self.restyle_changes();
        let mut state = self.ivars().state.borrow_mut();
        let selection = selection.map(to_range);
        let old = std::mem::replace(&mut state.selection, selection.clone());
        let touched: Vec<usize> = [&old, &selection]
            .into_iter()
            .filter_map(|selection| selected_block(&state.blocks, selection.as_ref()?))
            .filter(|&index| {
                let block = &state.blocks[index];
                block_runs(block, old.as_ref()) != block_runs(block, selection.as_ref())
            })
            .collect();
        self.restyle(&mut state, touched);
    }

    fn restyle(&self, state: &mut State, indices: impl IntoIterator<Item = usize>) {
        let Some(storage) = (unsafe { self.textStorage() }) else {
            return;
        };
        let State {
            blocks,
            selection,
            styler,
        } = state;
        let mut indices = indices.into_iter().peekable();
        if indices.peek().is_some() {
            storage.beginEditing();
            for index in indices {
                let block = &blocks[index];
                styler.apply(&storage, block.start, &block_runs(block, selection.as_ref()));
            }
            storage.endEditing();
        }
        if storage.length() == 0 {
            unsafe { self.setTypingAttributes(styler.attributes(Style::default())) };
        }
    }
}

fn to_range(range: NSRange) -> Range<usize> {
    range.location..range.end()
}

fn selected_block(blocks: &[Block], selection: &Range<usize>) -> Option<usize> {
    let index = blocks
        .partition_point(|block| block.start <= selection.start)
        .checked_sub(1)?;
    (selection.end <= blocks[index].start + blocks[index].len).then_some(index)
}

fn block_runs(block: &Block, selection: Option<&Range<usize>>) -> Vec<style::Run> {
    let local = selection
        .filter(|selection| selection.start >= block.start && selection.end <= block.start + block.len)
        .map(|selection| selection.start - block.start..selection.end - block.start);
    style::runs(block, local.as_ref())
}

fn changed_blocks(old: &[Block], new: &[Block]) -> Range<usize> {
    let same = |(a, b): &(&Block, &Block)| a.fingerprint == b.fingerprint && a.spans == b.spans;
    let prefix = old.iter().zip(new).take_while(same).count();
    let limit = old.len().min(new.len()) - prefix;
    let suffix = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take(limit)
        .take_while(same)
        .count();
    prefix..new.len() - suffix
}
