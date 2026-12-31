use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained, runtime::Sel, sel};
use objc2_app_kit::{NSControlStateValueOn, NSEventModifierFlags, NSMenu, NSMenuItem};
use objc2_foundation::NSString;

use crate::core::settings::{Action, Settings, Shortcut, Theme};

enum Keys {
    Fixed(&'static str),
    Chosen(Action),
}

use Keys::{Chosen, Fixed};

pub const WINDOWS: &str = "Window";

type Item = (&'static str, Sel, Keys);

pub fn build(mtm: MainThreadMarker, settings: &Settings) -> Retained<NSMenu> {
    let bar = NSMenu::new(mtm);
    let menus: [(&str, Vec<Item>); 6] = [
        (
            "MD Viewer",
            vec![
                ("About MD Viewer", sel!(showAbout:), Fixed("")),
                ("Settings…", sel!(toggleSettings:), Chosen(Action::Settings)),
                ("Quit MD Viewer", sel!(terminate:), Fixed("⌘Q")),
            ],
        ),
        (
            "File",
            vec![
                ("New", sel!(newFile:), Chosen(Action::NewFile)),
                ("New Window", sel!(newWindow:), Chosen(Action::NewWindow)),
                ("Open…", sel!(openDocument:), Chosen(Action::OpenFile)),
                ("Reopen Closed Tab", sel!(reopenTab:), Chosen(Action::ReopenTab)),
                ("Save", sel!(saveDocument:), Chosen(Action::Save)),
                ("Rename…", sel!(renameFile:), Chosen(Action::Rename)),
                ("Close Tab", sel!(closeTab:), Fixed("⌘W")),
                ("Close Window", sel!(performClose:), Fixed("⇧⌘W")),
            ],
        ),
        (
            "Edit",
            vec![
                ("Undo", sel!(undo:), Fixed("⌘Z")),
                ("Redo", sel!(redo:), Fixed("⇧⌘Z")),
                ("Cut", sel!(cut:), Fixed("⌘X")),
                ("Copy", sel!(copy:), Fixed("⌘C")),
                ("Paste", sel!(paste:), Fixed("⌘V")),
                ("Select All", sel!(selectAll:), Fixed("⌘A")),
                ("Find…", sel!(findInPage:), Chosen(Action::Find)),
                ("Find Next", sel!(findNext:), Chosen(Action::FindNext)),
                ("Find Previous", sel!(findPrevious:), Chosen(Action::FindPrevious)),
            ],
        ),
        (
            "Go",
            vec![
                ("Go to File…", sel!(goToFile:), Chosen(Action::GoToFile)),
                (
                    "Search in All Files…",
                    sel!(searchFiles:),
                    Chosen(Action::SearchFiles),
                ),
                ("Files Sidebar", sel!(toggleFiles:), Chosen(Action::ToggleSidebar)),
                ("Back", sel!(goBack:), Chosen(Action::Back)),
                ("Forward", sel!(goForward:), Chosen(Action::Forward)),
                ("Older Version", sel!(olderVersion:), Chosen(Action::OlderVersion)),
                ("Newer Version", sel!(newerVersion:), Chosen(Action::NewerVersion)),
                ("Compare with Now", sel!(compareVersions:), Fixed("")),
                ("Next Tab", sel!(nextTab:), Chosen(Action::NextTab)),
                ("Previous Tab", sel!(previousTab:), Chosen(Action::PreviousTab)),
            ],
        ),
        (
            "View",
            vec![
                ("Bigger", sel!(makeBigger:), Chosen(Action::Bigger)),
                ("Smaller", sel!(makeSmaller:), Chosen(Action::Smaller)),
                ("Actual Size", sel!(makeNormal:), Chosen(Action::NormalSize)),
                ("Reading Mode", sel!(toggleReading:), Chosen(Action::Reading)),
            ],
        ),
        (
            WINDOWS,
            vec![
                ("Minimize", sel!(performMiniaturize:), Fixed("⌘M")),
                ("Zoom", sel!(performZoom:), Fixed("")),
            ],
        ),
    ];
    for (title, items) in menus {
        let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(title));
        for (title, action, keys) in items {
            let shortcut = match keys {
                Fixed(keys) => Shortcut::parse(keys),
                Chosen(action) => settings.shortcut(action),
            };
            add_item(&menu, title, action, shortcut);
        }
        if title == "Go" {
            add_tab_numbers(&menu);
        }
        if title == "View" {
            add_same_key(&menu, settings);
            add_themes(&menu, mtm, settings.theme);
        }
        let item = NSMenuItem::new(mtm);
        item.setTitle(&NSString::from_str(title));
        item.setSubmenu(Some(&menu));
        bar.addItem(&item);
    }
    bar
}

const SHIFTED: [(char, char); 22] = [
    ('\t', '\u{19}'),
    ('`', '~'),
    ('1', '!'),
    ('2', '@'),
    ('3', '#'),
    ('4', '$'),
    ('5', '%'),
    ('6', '^'),
    ('7', '&'),
    ('8', '*'),
    ('9', '('),
    ('0', ')'),
    ('-', '_'),
    ('=', '+'),
    ('[', '{'),
    (']', '}'),
    ('\\', '|'),
    (';', ':'),
    ('\'', '"'),
    (',', '<'),
    ('.', '>'),
    ('/', '?'),
];

fn with_shift(key: char) -> String {
    let shifted = SHIFTED.iter().find(|(plain, _)| *plain == key);
    shifted.map_or_else(
        || key.to_uppercase().to_string(),
        |(_, shifted)| shifted.to_string(),
    )
}

fn add_item(menu: &NSMenu, title: &str, action: Sel, shortcut: Option<Shortcut>) -> Retained<NSMenuItem> {
    let key = shortcut.map(|shortcut| match shortcut.has_shift {
        true => with_shift(shortcut.key),
        false => shortcut.key.to_string(),
    });
    let item = unsafe {
        menu.addItemWithTitle_action_keyEquivalent(
            &NSString::from_str(title),
            Some(action),
            &NSString::from_str(&key.unwrap_or_default()),
        )
    };
    if let Some(shortcut) = shortcut {
        let flags = [
            (shortcut.has_command, NSEventModifierFlags::Command),
            (shortcut.has_control, NSEventModifierFlags::Control),
            (shortcut.has_option, NSEventModifierFlags::Option),
            (shortcut.has_shift, NSEventModifierFlags::Shift),
        ];
        let used = flags.into_iter().filter(|(is_on, _)| *is_on);
        let mask = used.fold(NSEventModifierFlags::empty(), |mask, (_, flag)| mask | flag);
        item.setKeyEquivalentModifierMask(mask);
    }
    item
}

fn add_tab_numbers(menu: &NSMenu) {
    for number in 1..=9 {
        let shortcut = Shortcut::parse(&format!("⌘{number}"));
        let item = add_item(menu, &format!("Tab {number}"), sel!(chooseTab:), shortcut);
        item.setTag(number - 1);
        item.setHidden(true);
        item.setAllowsKeyEquivalentWhenHidden(true);
    }
}

fn add_same_key(menu: &NSMenu, settings: &Settings) {
    let bigger = settings.shortcut(Action::Bigger);
    let Some(same) = bigger
        .filter(|shortcut| shortcut.key == '+')
        .map(|shortcut| Shortcut { key: '=', ..shortcut })
        .filter(|same| !settings.uses(*same))
    else {
        return;
    };
    let item = add_item(menu, "Bigger", sel!(makeBigger:), Some(same));
    item.setHidden(true);
    item.setAllowsKeyEquivalentWhenHidden(true);
}

fn add_themes(menu: &NSMenu, mtm: MainThreadMarker, current: Theme) {
    let title = NSString::from_str("Appearance");
    let themes = NSMenu::initWithTitle(NSMenu::alloc(mtm), &title);
    for (index, theme) in Theme::ALL.into_iter().enumerate() {
        let item = add_item(&themes, theme.name(), sel!(chooseTheme:), None);
        item.setTag(index as isize);
        if theme == current {
            item.setState(NSControlStateValueOn);
        }
    }
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    let item = NSMenuItem::new(mtm);
    item.setTitle(&title);
    item.setSubmenu(Some(&themes));
    menu.addItem(&item);
}
