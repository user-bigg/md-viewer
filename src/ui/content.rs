use std::cell::Cell;

use block2::DynBlock;
use objc2::{
    AnyThread, define_class, msg_send,
    rc::Retained,
    runtime::{Bool, ProtocolObject},
};
use objc2_app_kit::{
    NSTextContentManagerEnumerationOptions, NSTextContentStorage, NSTextElement, NSTextElementProvider,
    NSTextLocation,
};

type Location = ProtocolObject<dyn NSTextLocation>;
type ElementBlock<'a> = DynBlock<dyn Fn(*mut NSTextElement) -> Bool + 'a>;

const MOST_RETURNS: usize = 500;

thread_local! {
    static SEARCH: Cell<Search> = const { Cell::new(Search::NONE) };
}

#[derive(Clone, Copy)]
struct Search {
    is_running: bool,
    last: isize,
    returns: usize,
}

impl Search {
    const NONE: Self = Self {
        is_running: false,
        last: -1,
        returns: 0,
    };
}

pub fn search_place(search: impl FnOnce()) {
    let before = SEARCH.replace(Search {
        is_running: true,
        ..Search::NONE
    });
    search();
    SEARCH.set(before);
}

pub fn is_search_lost() -> bool {
    let search = SEARCH.get();
    let is_lost = search.returns >= MOST_RETURNS;
    if is_lost {
        SEARCH.set(Search { returns: 0, ..search });
    }
    is_lost
}

define_class!(
    #[unsafe(super(NSTextContentStorage))]
    #[name = "MDVContent"]
    pub struct Content;

    impl Content {
        #[unsafe(method_id(enumerateTextElementsFromLocation:options:usingBlock:))]
        fn enumerate(
            &self,
            start: Option<&Location>,
            options: NSTextContentManagerEnumerationOptions,
            block: &ElementBlock<'_>,
        ) -> Option<Retained<Location>> {
            let is_back = options.contains(NSTextContentManagerEnumerationOptions::Reverse);
            let end = (is_back && start.is_none()).then(|| self.documentRange().endLocation());
            if !is_back && let Some(start) = start {
                self.watch_search(start);
            }
            unsafe {
                msg_send![
                    super(self),
                    enumerateTextElementsFromLocation: start.or(end.as_deref()),
                    options: options,
                    usingBlock: block
                ]
            }
        }
    }
);

impl Content {
    pub fn new() -> Retained<Self> {
        unsafe { msg_send![super(Self::alloc().set_ivars(())), init] }
    }

    fn watch_search(&self, start: &Location) {
        let search = SEARCH.get();
        if search.is_running {
            let place = self.offsetFromLocation_toLocation(&self.documentRange().location(), start);
            let returns = search.returns + usize::from(place <= search.last);
            SEARCH.set(Search {
                last: place,
                returns,
                ..search
            });
        }
    }
}
