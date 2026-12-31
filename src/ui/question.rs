use std::cell::Cell;

use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, Sel},
    sel,
};
use objc2_app_kit::{
    NSApplication, NSBezierPath, NSButton, NSColor, NSEvent, NSFont, NSFontAttributeName,
    NSForegroundColorAttributeName, NSLineBreakMode, NSMutableParagraphStyle, NSParagraphStyleAttributeName,
    NSTextAlignment, NSTextField, NSView, NSWindow,
};
use objc2_foundation::{
    NSArray, NSAttributedString, NSDictionary, NSPoint, NSProcessInfo, NSRect, NSSize, NSString,
};

use super::{
    colors,
    panel::{self, Panel},
    theme,
};

const ANSWER_KEYS: [&str; 3] = ["\r", "\u{3}", " "];

pub struct Question<'a> {
    pub title: &'a str,
    pub text: &'a str,
    pub answers: &'a [&'a str],
    pub chosen: usize,
    pub on_escape: usize,
    pub is_sudden: bool,
}

pub struct Ivars {
    buttons: Vec<Retained<NSButton>>,
    chosen: Cell<usize>,
    on_escape: usize,
    quiet_since: Cell<f64>,
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "MDVAnswers"]
    #[ivars = Ivars]
    struct Answers;

    impl Answers {
        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_focus(&self) -> bool {
            true
        }

        #[unsafe(method(performKeyEquivalent:))]
        fn key_equivalent(&self, _event: &NSEvent) -> bool {
            false
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            let keys = event.charactersIgnoringModifiers().map(|keys| keys.to_string());
            let keys = keys.unwrap_or_default();
            let is_answer = ANSWER_KEYS.contains(&keys.as_str());
            let is_typing = event.timestamp() < self.ivars().quiet_since.get();
            if is_typing && (is_answer || keys.chars().any(char::is_alphanumeric)) {
                self.ivars().quiet_since.set(event.timestamp() + theme::QUESTION_PAUSE);
                return;
            }
            if !event.isARepeat() || !is_answer {
                self.interpretKeyEvents(&NSArray::from_slice(&[event]));
            }
        }

        #[unsafe(method(doCommandBySelector:))]
        fn do_command(&self, command: Sel) {
            self.run(command);
        }

        #[unsafe(method(insertText:))]
        fn insert_text(&self, text: &AnyObject) {
            if text.downcast_ref::<NSString>().is_some_and(|text| text.to_string() == " ") {
                self.answer(self.ivars().chosen.get());
            }
        }

        #[unsafe(method(pressed:))]
        fn pressed(&self, button: &NSButton) {
            self.answer(button.tag() as usize);
        }

        #[unsafe(method(drawRect:))]
        fn draw(&self, _area: NSRect) {
            if let Some(button) = self.ivars().buttons.get(self.ivars().chosen.get()) {
                colors::chosen().setFill();
                let radius = theme::ROW_RADIUS;
                NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(button.frame(), radius, radius).fill();
            }
        }
    }
);

impl Answers {
    fn run(&self, command: Sel) {
        let (chosen, last) = (self.ivars().chosen.get(), self.ivars().buttons.len() - 1);
        if command == sel!(moveLeft:) || command == sel!(moveUp:) {
            self.choose(chosen.saturating_sub(1));
        } else if command == sel!(moveRight:) || command == sel!(moveDown:) {
            self.choose((chosen + 1).min(last));
        } else if command == sel!(insertTab:) {
            self.choose(if chosen == last { 0 } else { chosen + 1 });
        } else if command == sel!(insertBacktab:) {
            self.choose(if chosen == 0 { last } else { chosen - 1 });
        } else if command == sel!(insertNewline:) {
            self.answer(chosen);
        } else if command == sel!(cancelOperation:) {
            self.answer(self.ivars().on_escape);
        }
    }

    fn choose(&self, index: usize) {
        if self.ivars().chosen.replace(index) != index {
            panel::announce(self.mtm(), &self.ivars().buttons[index].title().to_string());
        }
        self.setNeedsDisplay(true);
    }

    fn answer(&self, index: usize) {
        self.choose(index);
        NSApplication::sharedApplication(self.mtm()).stopModalWithCode(index as isize);
    }
}

impl Question<'_> {
    pub fn ask(&self, mtm: MainThreadMarker, parent: Option<&NSWindow>) -> usize {
        let (panel, inside) = Panel::create(mtm);
        panel.setTitle(&NSString::from_str(self.title));
        let title = label(mtm, self.title, theme::PALETTE_QUERY_FONT, &NSColor::labelColor());
        let text = label(
            mtm,
            self.text,
            theme::QUESTION_FONT,
            &NSColor::secondaryLabelColor(),
        );
        let room = theme::PALETTE_WIDTH - theme::QUESTION_EDGE * 2.0;
        let height = |field: &NSTextField| {
            let bounds = NSRect::new(NSPoint::ZERO, NSSize::new(room, theme::QUESTION_TALLEST));
            let needed = field.cell().map(|cell| cell.cellSizeForBounds(bounds).height);
            needed.unwrap_or(0.0).ceil()
        };
        let (title_height, text_height) = (height(&title), height(&text));
        let line = theme::PALETTE_NAME_ROW + theme::PALETTE_LIST_EDGE * 2.0;
        let text_y = line + theme::QUESTION_BOTTOM;
        let title_y = text_y + text_height + theme::QUESTION_GAP;
        let whole = title_y + title_height + theme::QUESTION_TOP;
        let place = |y: f64, height: f64| {
            NSRect::new(
                NSPoint::new(theme::QUESTION_EDGE - 2.0, y),
                NSSize::new(room + 4.0, height),
            )
        };
        title.setFrame(place(title_y, title_height));
        text.setFrame(place(text_y, text_height));

        let separator = panel::separator(mtm);
        let width = theme::PALETTE_WIDTH;
        separator.setFrame(NSRect::new(NSPoint::new(0.0, line), NSSize::new(width, 1.0)));

        let count = self.answers.len() as f64;
        let (edge, gap) = (theme::PALETTE_LIST_EDGE, theme::QUESTION_BETWEEN);
        let share = ((width - 2.0 - edge * 2.0 - gap * (count - 1.0)) / count).floor();
        let buttons = self.answers.iter().enumerate().map(|(index, answer)| {
            let button = button(mtm, answer, index);
            let x = edge + index as f64 * (share + gap);
            button.setFrame(NSRect::new(
                NSPoint::new(x, edge),
                NSSize::new(share, theme::PALETTE_NAME_ROW),
            ));
            button
        });
        let this = Answers::alloc(mtm).set_ivars(Ivars {
            buttons: buttons.collect(),
            chosen: Cell::new(self.chosen),
            on_escape: self.on_escape,
            quiet_since: Cell::new(match self.is_sudden {
                true => NSProcessInfo::processInfo().systemUptime() + theme::QUESTION_PAUSE,
                false => 0.0,
            }),
        });
        let frame = NSRect::new(NSPoint::ZERO, NSSize::new(width - 2.0, line));
        let answers: Retained<Answers> = unsafe { msg_send![super(this), initWithFrame: frame] };
        for button in &answers.ivars().buttons {
            unsafe { button.setTarget(Some(&answers)) };
            answers.addSubview(button);
        }
        panel.show_over(parent);
        panel.place(whole);
        inside.addSubview(&title);
        inside.addSubview(&text);
        inside.addSubview(&separator);
        inside.addSubview(&answers);
        panel.makeFirstResponder(Some(&answers));
        let chosen = self.answers.get(self.chosen).unwrap_or(&"");
        panel::announce(mtm, &format!("{} {} {chosen}", self.title, self.text));
        let answer = usize::try_from(panel.run()).ok();
        answer
            .filter(|answer| *answer < self.answers.len())
            .unwrap_or(self.on_escape)
    }
}

fn label(mtm: MainThreadMarker, text: &str, size: f64, color: &NSColor) -> Retained<NSTextField> {
    let field = NSTextField::wrappingLabelWithString(&NSString::from_str(text), mtm);
    field.setFont(Some(&NSFont::systemFontOfSize(size)));
    field.setTextColor(Some(color));
    field.setSelectable(false);
    field.setLineBreakMode(NSLineBreakMode::ByWordWrapping);
    field
}

fn button(mtm: MainThreadMarker, title: &str, index: usize) -> Retained<NSButton> {
    let text = NSString::from_str(title);
    let button = unsafe { NSButton::buttonWithTitle_target_action(&text, None, Some(sel!(pressed:)), mtm) };
    button.setBordered(false);
    button.setRefusesFirstResponder(true);
    button.setTag(index as isize);
    let paragraph = NSMutableParagraphStyle::new();
    paragraph.setAlignment(NSTextAlignment::Center);
    let (font, color) = (
        NSFont::systemFontOfSize(theme::PALETTE_FONT),
        NSColor::labelColor(),
    );
    let keys = unsafe {
        [
            NSFontAttributeName,
            NSForegroundColorAttributeName,
            NSParagraphStyleAttributeName,
        ]
    };
    let values: [&AnyObject; 3] = [font.as_ref(), color.as_ref(), paragraph.as_ref()];
    let attributes = NSDictionary::from_slices(&keys, &values);
    let title = unsafe { NSAttributedString::new_with_attributes(&text, &attributes) };
    button.setAttributedTitle(&title);
    button
}
