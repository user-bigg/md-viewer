use std::{
    cell::OnceCell,
    path::{Path, PathBuf},
    rc::Rc,
};

use objc2::{
    MainThreadMarker,
    rc::{Retained, Weak},
};
use objc2_app_kit::NSWindow;

use super::{
    files::{Ask, Unsaved},
    place,
    question::Question,
    recent,
};

pub struct Alerts {
    mtm: MainThreadMarker,
    window: Rc<OnceCell<Weak<NSWindow>>>,
}

impl Alerts {
    pub fn new(mtm: MainThreadMarker, window: Rc<OnceCell<Weak<NSWindow>>>) -> Self {
        Self { mtm, window }
    }

    fn window(&self) -> Option<Retained<NSWindow>> {
        self.window.get()?.load().filter(|window| window.isVisible())
    }

    fn ask(&self, question: &Question) -> usize {
        question.ask(self.mtm, self.window().as_deref())
    }
}

impl Ask for Alerts {
    fn about_unsaved(&self, name: &str) -> Unsaved {
        let answer = self.ask(&Question {
            title: &format!("Save “{name}”?"),
            text: "Your changes will be lost if you do not save them.",
            answers: &["Don’t Save", "Cancel", "Save"],
            chosen: 2,
            on_escape: 1,
            is_sudden: false,
        });
        match answer {
            0 => Unsaved::Discard,
            2 => Unsaved::Save,
            _ => Unsaved::Cancel,
        }
    }

    fn whether_to_reload(&self, name: &str) -> bool {
        let answer = self.ask(&Question {
            title: &format!("Reload “{name}”?"),
            text: "Changed by another program. Your unsaved text will be replaced, ⌘Z brings it back.",
            answers: &["Keep Mine", "Reload"],
            chosen: 1,
            on_escape: 0,
            is_sudden: true,
        });
        answer == 1
    }

    fn whether_to_overwrite(&self, name: &str) -> bool {
        let answer = self.ask(&Question {
            title: &format!("Replace “{name}”?"),
            text: "Another program changed it. Saving replaces that version with yours.",
            answers: &["Replace", "Cancel"],
            chosen: 1,
            on_escape: 1,
            is_sudden: false,
        });
        answer == 0
    }

    fn where_to_save(&self, usual: &Path) -> Option<PathBuf> {
        place::ask(self.mtm, self.window().as_deref(), usual, &recent::paths())
    }

    fn show_error(&self, title: &str, reason: &str) {
        let mut letters = reason.trim_end_matches('.').chars();
        let first = letters.next().map(|first| first.to_uppercase().to_string());
        self.ask(&Question {
            title,
            text: &format!("{}{}.", first.unwrap_or_default(), letters.as_str()),
            answers: &["OK"],
            chosen: 0,
            on_escape: 0,
            is_sudden: false,
        });
    }
}
