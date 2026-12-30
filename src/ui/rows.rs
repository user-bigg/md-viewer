use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained};
use objc2_app_kit::{NSBezierPath, NSTableRowView};
use objc2_foundation::{NSInsetRect, NSRect};

use super::{colors, theme};

define_class!(
    #[unsafe(super(NSTableRowView))]
    #[thread_kind = MainThreadOnly]
    #[name = "MDVQuietRow"]
    pub struct QuietRow;

    impl QuietRow {
        #[unsafe(method(isEmphasized))]
        fn is_emphasized(&self) -> bool {
            false
        }

        #[unsafe(method(drawSelectionInRect:))]
        fn draw_selection(&self, _area: NSRect) {
            let place = NSInsetRect(self.bounds(), theme::ROW_INSET, 0.0);
            colors::chosen().setFill();
            NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(
                place,
                theme::ROW_RADIUS,
                theme::ROW_RADIUS,
            )
            .fill();
        }
    }
);

impl QuietRow {
    pub fn create(mtm: MainThreadMarker) -> Retained<NSTableRowView> {
        let row: Retained<Self> = unsafe { msg_send![Self::alloc(mtm), init] };
        row.into_super()
    }
}
