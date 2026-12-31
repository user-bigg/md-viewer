use std::rc::Rc;

use objc2::{DefinedClass, msg_send, rc::Weak, runtime::AnyObject, sel};
use objc2_app_kit::NSView;
use objc2_foundation::{NSArray, NSRect, NSRunLoopCommonModes};

use super::{Editor, meets};
use crate::ui::{film, images::Picture, theme};

impl Editor {
    pub fn run_films_soon(&self) {
        if self.ivars().is_seeking_films.replace(true) {
            return;
        }
        let modes = NSArray::from_slice(&[unsafe { NSRunLoopCommonModes }]);
        let none = None::<&AnyObject>;
        let _: () = unsafe {
            msg_send![self, performSelector: sel!(runFilms), withObject: none, afterDelay: 0.0f64, inModes: &*modes]
        };
    }

    pub(super) fn run_films(&self) {
        let films = &self.ivars().films;
        if self.is_covered() || !film::is_watched(self) {
            films.take();
            return;
        }
        let shown = self.shown_films();
        let is_shown = |picture: &Rc<Picture>| shown.iter().any(|(_, known)| Rc::ptr_eq(known, picture));
        films.borrow_mut().retain(|(picture, _)| is_shown(picture));
        for (_, picture) in &shown {
            let is_known = |(known, _): &(Rc<Picture>, _)| Rc::ptr_eq(known, picture);
            if films.borrow().iter().any(is_known) {
                continue;
            }
            let editor = Weak::from(self);
            let film = picture.play(move || {
                if let Some(editor) = editor.load() {
                    editor.redraw_films();
                }
            });
            films.borrow_mut().push((picture.clone(), film));
        }
    }

    pub fn film_frames(&self) -> Vec<usize> {
        let films = self.ivars().films.borrow();
        films.iter().map(|(picture, _)| picture.frame()).collect()
    }

    fn shown_films(&self) -> Vec<(NSRect, Rc<Picture>)> {
        let mut films = Vec::new();
        let mut near = self.visibleRect();
        near.origin.y -= theme::OVERDRAW;
        near.size.height += theme::OVERDRAW * 2.0;
        self.for_each_shown(theme::OVERDRAW, |line, _| {
            let Some(decoration) = line.decoration() else {
                return;
            };
            if let Some((picture, _)) = &decoration.details().image
                && let Some(area) = self.image_area(line)
                && meets(area, near)
                && picture.is_film()
            {
                films.push((area, picture.clone()));
            }
        });
        films
    }

    fn redraw_films(&self) {
        for (area, _) in self.shown_films() {
            redraw_area(self, area);
        }
    }
}

fn redraw_area(view: &NSView, area: NSRect) {
    view.setNeedsDisplayInRect(area);
    for child in view.subviews() {
        if meets(child.frame(), area) {
            redraw_area(&child, view.convertRect_toView(area, Some(&child)));
        }
    }
}
