use std::{
    cell::{OnceCell, RefCell},
    fs,
    path::Path,
    rc::Rc,
};

use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::{Retained, Weak},
    sel,
};
use objc2_app_kit::{
    NSColor, NSCursor, NSEvent, NSFont, NSFontAttributeName, NSForegroundColorAttributeName, NSRectFill,
    NSStringDrawing, NSView, NSWindowDidChangeOcclusionStateNotification,
};
use objc2_core_foundation::CGRect;
use objc2_foundation::{
    NSDictionary, NSNotification, NSNotificationCenter, NSPoint, NSRect, NSSize, NSString, NSURL,
    NSURLLocalizedTypeDescriptionKey,
};

use super::{
    film::{self, Film},
    fragment,
    images::{Images, Picture},
    theme,
};
use crate::core::formats;

#[derive(Clone)]
pub struct Exhibit {
    picture: Option<Rc<Picture>>,
    title: String,
    details: String,
}

impl Exhibit {
    pub fn picture(path: &Path) -> Option<Self> {
        let picture = Images::page(path)?;
        let size = picture.size();
        Some(Self {
            picture: Some(Rc::new(picture)),
            title: String::new(),
            details: format!("{:.0} × {:.0} · {}", size.width, size.height, weight(path)),
        })
    }

    pub fn binary(path: &Path) -> Self {
        let kind = kind_of(path).unwrap_or_else(|| "Unknown format".to_owned());
        Self {
            picture: None,
            title: "Binary file".to_owned(),
            details: format!("{kind} · {}", weight(path)),
        }
    }

    pub fn text(&self) -> String {
        format!("{} {}", self.title, self.details).trim().to_owned()
    }
}

fn weight(path: &Path) -> String {
    formats::size_of(fs::metadata(path).map_or(0, |metadata| metadata.len()))
}

fn kind_of(path: &Path) -> Option<String> {
    let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
    let mut value = None;
    unsafe { url.getResourceValue_forKey_error(&mut value, NSURLLocalizedTypeDescriptionKey) }.ok()?;
    let kind = value?.downcast::<NSString>().ok()?.to_string();
    (!kind.is_empty()).then_some(kind)
}

type PressHandler = Box<dyn Fn()>;

pub struct Ivars {
    exhibit: Exhibit,
    on_press: OnceCell<PressHandler>,
    film: RefCell<Option<Film>>,
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "MDVExhibit"]
    #[ivars = Ivars]
    pub struct ExhibitView;

    impl ExhibitView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _event: &NSEvent) {
            if let Some(call) = self.ivars().on_press.get() {
                call();
            }
        }

        #[unsafe(method(viewDidMoveToWindow))]
        fn moved_to_window(&self) {
            self.run_film();
            if self.window().is_none()
                && let Some(picture) = &self.ivars().exhibit.picture
            {
                picture.forget();
            }
        }

        #[unsafe(method(visibilityChanged:))]
        fn visibility_changed(&self, _notification: &NSNotification) {
            self.run_film();
        }

        #[unsafe(method(resetCursorRects))]
        fn reset_cursor_rects(&self) {
            self.addCursorRect_cursor(self.bounds(), &NSCursor::arrowCursor());
        }

        #[unsafe(method(setFrameSize:))]
        fn set_frame_size(&self, size: NSSize) {
            let _: () = unsafe { msg_send![super(self), setFrameSize: size] };
            self.setNeedsDisplay(true);
        }

        #[unsafe(method(drawRect:))]
        fn draw(&self, area: NSRect) {
            NSColor::textBackgroundColor().setFill();
            NSRectFill(area);
            self.draw_exhibit(&self.ivars().exhibit);
        }
    }
);

impl ExhibitView {
    pub fn new(mtm: MainThreadMarker, exhibit: Exhibit, on_press: impl Fn() + 'static) -> Retained<Self> {
        let press = OnceCell::new();
        let _ = press.set(Box::new(on_press) as PressHandler);
        let this = Self::alloc(mtm).set_ivars(Ivars {
            exhibit,
            on_press: press,
            film: RefCell::default(),
        });
        let view: Retained<Self> = unsafe { msg_send![super(this), init] };
        view.setClipsToBounds(true);
        unsafe {
            NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
                &view,
                sel!(visibilityChanged:),
                Some(NSWindowDidChangeOcclusionStateNotification),
                None,
            );
        }
        view
    }

    pub fn text(&self) -> String {
        self.ivars().exhibit.text()
    }

    fn run_film(&self) {
        let picture = self.ivars().exhibit.picture.as_ref();
        let Some(picture) = picture.filter(|picture| film::is_watched(self) && picture.is_film()) else {
            self.ivars().film.take();
            return;
        };
        if self.ivars().film.borrow().is_some() {
            return;
        }
        let view = Weak::from(self);
        let film = picture.play(move || {
            if let Some(view) = view.load() {
                view.setNeedsDisplay(true);
            }
        });
        self.ivars().film.replace(Some(film));
    }

    fn draw_exhibit(&self, exhibit: &Exhibit) {
        let whole = self.bounds().size;
        let below = theme::EXHIBIT_LINE + theme::EXHIBIT_GAP;
        let middle = (whole.height / 2.0).round();
        let Some(picture) = &exhibit.picture else {
            let line = theme::EXHIBIT_LINE;
            self.draw_line(
                &exhibit.title,
                theme::EXHIBIT_TITLE,
                &NSColor::labelColor(),
                middle - line,
            );
            self.draw_line(
                &exhibit.details,
                theme::EXHIBIT_FONT,
                &NSColor::secondaryLabelColor(),
                middle + theme::EXHIBIT_GAP / 2.0,
            );
            return;
        };
        let natural = picture.size();
        let room = NSSize::new(
            (whole.width - theme::EXHIBIT_MARGIN * 2.0).max(1.0),
            (whole.height - theme::EXHIBIT_MARGIN * 2.0 - below).max(1.0),
        );
        let scale = (room.width / natural.width)
            .min(room.height / natural.height)
            .min(1.0);
        let size = NSSize::new(
            (natural.width * scale).round().max(1.0),
            (natural.height * scale).round().max(1.0),
        );
        let top = ((whole.height - size.height - below) / 2.0).round();
        let left = ((whole.width - size.width) / 2.0).round();
        if let Some(image) = picture.image(1.0, size) {
            fragment::draw_scaled(&image, CGRect::new(NSPoint::new(left, top), size));
        }
        self.draw_line(
            &exhibit.details,
            theme::EXHIBIT_FONT,
            &NSColor::secondaryLabelColor(),
            top + size.height + theme::EXHIBIT_GAP,
        );
    }

    fn draw_line(&self, text: &str, size: f64, color: &NSColor, top: f64) {
        let font = NSFont::systemFontOfSize(size);
        let keys = unsafe { [NSFontAttributeName, NSForegroundColorAttributeName] };
        let values: [&objc2::runtime::AnyObject; 2] = [font.as_ref(), color.as_ref()];
        let attributes = NSDictionary::from_slices(&keys, &values);
        let text = NSString::from_str(text);
        let width = unsafe { text.sizeWithAttributes(Some(&attributes)) }.width;
        let left = ((self.bounds().size.width - width) / 2.0)
            .max(theme::EXHIBIT_GAP)
            .round();
        unsafe { text.drawAtPoint_withAttributes(NSPoint::new(left, top.round()), Some(&attributes)) };
    }
}
