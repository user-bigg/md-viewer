use std::rc::Rc;

use objc2::rc::Retained;
use objc2_app_kit::{NSScrollView, NSView};

use super::{
    Files,
    past::{Past, line_in, marks},
};
use crate::{
    core::changes::{self, Change, Differences},
    ui::{background, editor::Editor, strip::Aside, theme},
};

pub(super) struct Comparison {
    differences: Differences,
    back: Vec<Change>,
    old_starts: Vec<usize>,
    new_starts: Vec<usize>,
    mark: u64,
}

impl Comparison {
    fn new(old: &str, new: &str, mark: u64) -> Self {
        let differences = changes::differences(old, new);
        Self {
            back: changes::flipped(&differences.changes),
            old_starts: changes::starts(old),
            new_starts: changes::starts(new),
            differences,
            mark,
        }
    }

    fn count(&self) -> usize {
        self.differences.changes.len()
    }
}

impl Files {
    pub fn is_comparing(&self) -> bool {
        self.past().is_some_and(|past| past.comparison.borrow().is_some())
    }

    pub fn compare_versions(&self) {
        match self.past() {
            Some(past) if !past.is_now() => self.toggle_comparison(),
            _ => {
                self.wants_pair.set(true);
                self.walk(true);
            }
        }
    }

    pub fn toggle_comparison(&self) {
        let Some(past) = self.past().filter(|past| !past.is_now()) else {
            return;
        };
        if !past.is_shown() {
            self.wants_pair.set(!self.is_comparing());
        } else if self.is_comparing() {
            self.stop_comparing(&past);
            self.show_version(&past);
        } else if self.stage.has_room_for_pair() {
            self.start_comparing(&past);
        }
    }

    fn start_comparing(&self, past: &Rc<Past>) {
        let (editor, scroll) = &past.page;
        self.stage.pair_current(scroll);
        self.fit_editor(editor);
        past.tab.editor.make_room_below(theme::STRIP_HEIGHT);
        self.compare(past);
        for (is_past_side, editor) in [(true, editor), (false, &past.tab.editor)] {
            let this = self.this.clone();
            editor.on_scroll(Some(Rc::new(move || {
                if let Some(files) = this.upgrade() {
                    files.follow_scroll(is_past_side);
                }
            })));
        }
        self.align(past, true);
        let comparison = past.comparison.borrow().clone();
        if comparison.is_some_and(|comparison| comparison.count() > 0 && !shows_change(past, &comparison)) {
            self.step_change(false);
        }
        self.show_strip(past);
        self.show_state();
    }

    pub(super) fn stop_comparing(&self, past: &Past) {
        if past.comparison.take().is_none() {
            return;
        }
        past.chosen.set(None);
        past.tab.editor.make_room_below(0.0);
        for editor in [&past.page.0, &past.tab.editor] {
            editor.on_scroll(None);
            editor.set_differences(Vec::new(), false);
            editor.set_marks(Vec::new());
        }
    }

    pub(super) fn compare(&self, past: &Past) {
        let old = Self::text_of(past, past.index.get()).unwrap_or_else(|| Rc::from(""));
        let new = plain_source(past);
        self.show_comparison(
            past,
            &old,
            &new,
            Comparison::new(&old, &new, past.tab.editor.text_mark()),
        );
    }

    fn show_comparison(&self, past: &Past, old: &str, new: &str, comparison: Comparison) {
        let differences = &comparison.differences;
        let (editor, now) = (&past.page.0, &past.tab.editor);
        editor.set_differences(differences.gone.clone(), true);
        editor.set_marks(marks(old, &comparison.back));
        now.set_differences(differences.added.clone(), false);
        now.set_marks(marks(new, &differences.changes));
        past.chosen.set(None);
        past.comparison.replace(Some(Rc::new(comparison)));
    }

    pub(super) fn refresh_comparison(&self) {
        let Some(past) = self.past() else {
            return;
        };
        let mark = past.tab.editor.text_mark();
        let is_known = past
            .comparison
            .borrow()
            .as_ref()
            .is_none_or(|known| known.mark == mark);
        if is_known || past.is_reading.replace(true) {
            return;
        }
        let old = Self::text_of(&past, past.index.get()).unwrap_or_else(|| Rc::from(""));
        let (old, new, index) = (old.to_string(), plain_source(&past), past.index.get());
        let job = move || {
            let comparison = Comparison::new(&old, &new, mark);
            (old, new, comparison)
        };
        let this = self.this.clone();
        background::run(self.mtm, job, move |(old, new, comparison)| {
            past.is_reading.set(false);
            let Some(files) = this.upgrade().filter(|files| files.is_past(&past)) else {
                return;
            };
            if past.comparison.borrow().is_none() {
                return;
            }
            if past.index.get() == index && past.tab.editor.text_mark() == mark {
                past.notice_edits(&new);
                files.show_comparison(&past, &old, &new, comparison);
                files.show_strip(&past);
            } else {
                files.refresh_comparison();
            }
        });
    }

    fn follow_scroll(&self, is_past_side: bool) {
        let Some(past) = self.past().filter(|past| !past.is_following.get()) else {
            return;
        };
        if self.window.inLiveResize() {
            return;
        }
        if past.chosen.take().is_some() {
            self.show_strip(&past);
        }
        self.align(&past, is_past_side);
    }

    pub(super) fn align(&self, past: &Past, is_past_side: bool) {
        let Some(comparison) = past.comparison.borrow().clone() else {
            return;
        };
        let was_following = past.is_following.replace(true);
        let (old, new) = (&past.page.0, &past.tab.editor);
        let (from, to, changes, starts, others) = match is_past_side {
            true => (
                old,
                new,
                &comparison.differences.changes,
                &comparison.old_starts,
                &comparison.new_starts,
            ),
            false => (
                new,
                old,
                &comparison.back,
                &comparison.new_starts,
                &comparison.old_starts,
            ),
        };
        if let Some((place, offset)) = from.top_line() {
            let (line, is_same) = changes::counterpart(line_in(starts, place), changes);
            let place = others.get(line).or(others.last()).copied().unwrap_or(0);
            if is_same {
                to.set_top_line(place, offset);
            } else {
                to.bring(place, 0.0);
            }
        }
        past.is_following.set(was_following);
    }

    pub fn step_change(&self, is_back: bool) {
        let Some(past) = self.past() else {
            return;
        };
        let Some(comparison) = past.comparison.borrow().clone() else {
            return;
        };
        let count = comparison.count();
        if count == 0 {
            return;
        }
        let changes = &comparison.differences.changes;
        let (old, new) = (&past.page.0, &past.tab.editor);
        let index = match past.chosen.get() {
            Some(index) if is_back => (index + count - 1) % count,
            Some(index) => (index + 1) % count,
            None => {
                let top = old.top_line().map_or(0, |(place, _)| place);
                let top = line_in(&comparison.old_starts, top);
                let next = changes.partition_point(|change| change.old.start < top);
                if is_back {
                    (next + count - 1) % count
                } else {
                    next % count
                }
            }
        };
        let change = &changes[index];
        let start = |starts: &[usize], line: usize| starts.get(line).or(starts.last()).copied().unwrap_or(0);
        let was_following = past.is_following.replace(true);
        let before = start(&comparison.old_starts, change.old.start);
        let after = start(&comparison.new_starts, change.new.start);
        old.bring(before, theme::PAST_PLACE);
        if let Some(place) = old.distance_from_top(before) {
            new.bring_exactly(after, place);
        }
        if let Some(place) = new.distance_from_top(after) {
            old.bring_exactly(before, place);
        }
        for (editor, starts, lines) in [
            (old, &comparison.old_starts, &change.old),
            (new, &comparison.new_starts, &change.new),
        ] {
            let (first, last) = (
                start(starts, lines.start),
                start(starts, lines.end.saturating_sub(1)),
            );
            let is_low = editor
                .distance_from_top(first)
                .is_some_and(|place| place > theme::PAST_PLACE + 1.0);
            if !lines.is_empty() && is_low && !shows(editor, last) {
                editor.bring(first, theme::PAST_PLACE);
            }
        }
        past.is_following.set(was_following);
        past.chosen.set(Some(index));
        self.show_strip(&past);
    }

    pub(super) fn aside(&self, past: &Past) -> Option<Aside> {
        if past.is_now() || past.is_lost() {
            return None;
        }
        let Some(comparison) = past.comparison.borrow().clone() else {
            return self.stage.has_room_for_pair().then(|| Aside {
                text: "Compare ↩".to_owned(),
                is_active: true,
            });
        };
        let count = comparison.count();
        let text = match (count, past.chosen.get()) {
            (0, _) => "No changes".to_owned(),
            (_, Some(index)) => format!("{} of {count} ↑↓", index + 1),
            (1, None) => "1 change ↑↓".to_owned(),
            (_, None) => format!("{count} changes ↑↓"),
        };
        Some(Aside {
            text,
            is_active: count > 0,
        })
    }

    pub(super) fn press_aside(&self) {
        if self.is_comparing() {
            self.step_change(false);
        } else {
            self.toggle_comparison();
        }
    }

    pub fn aside_text(&self) -> Option<String> {
        Some(self.past()?.strip.aside()?.text)
    }

    pub fn past_editor(&self) -> Option<Retained<Editor>> {
        Some(self.past()?.page.0.clone())
    }

    pub(super) fn is_focused(&self, page: &Retained<NSScrollView>) -> bool {
        let focus = self.window.firstResponder();
        let view = focus.and_then(|focus| focus.downcast::<NSView>().ok());
        view.is_some_and(|view| view.isDescendantOf(page))
    }
}

fn plain_source(past: &Past) -> String {
    let source = past.tab.editor.source();
    source.trim_start_matches('\u{feff}').to_owned()
}

fn shows(editor: &Editor, place: usize) -> bool {
    let shown = editor.shown_range().unwrap_or_default();
    (shown.location..shown.end().max(shown.location + 1)).contains(&place)
}

fn shows_change(past: &Past, comparison: &Comparison) -> bool {
    let place = |starts: &[usize], line: usize| starts.get(line).copied();
    comparison.differences.changes.iter().any(|change| {
        let (old, new) = (
            place(&comparison.old_starts, change.old.start),
            place(&comparison.new_starts, change.new.start),
        );
        !change.old.is_empty() && old.is_some_and(|place| shows(&past.page.0, place))
            || !change.new.is_empty() && new.is_some_and(|place| shows(&past.tab.editor, place))
    })
}
