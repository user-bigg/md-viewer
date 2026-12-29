use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained, runtime::Sel, sel};
use objc2_app_kit::{NSMenu, NSMenuItem};
use objc2_foundation::NSString;

pub fn build(mtm: MainThreadMarker) -> Retained<NSMenu> {
    let bar = NSMenu::new(mtm);
    add_submenu(
        &bar,
        mtm,
        "MD Viewer",
        &[("Quit MD Viewer", sel!(terminate:), "q")],
    );
    add_submenu(
        &bar,
        mtm,
        "File",
        &[
            ("Open…", sel!(openDocument:), "o"),
            ("Save", sel!(saveDocument:), "s"),
            ("Close", sel!(performClose:), "w"),
        ],
    );
    add_submenu(
        &bar,
        mtm,
        "Edit",
        &[
            ("Undo", sel!(undo:), "z"),
            ("Redo", sel!(redo:), "Z"),
            ("Cut", sel!(cut:), "x"),
            ("Copy", sel!(copy:), "c"),
            ("Paste", sel!(paste:), "v"),
            ("Select All", sel!(selectAll:), "a"),
            ("Find…", sel!(findInPage:), "f"),
            ("Find Next", sel!(findNext:), "g"),
            ("Find Previous", sel!(findPrevious:), "G"),
        ],
    );
    add_submenu(
        &bar,
        mtm,
        "Go",
        &[
            ("Go to File…", sel!(goToFile:), "p"),
            ("Search in All Files…", sel!(searchFiles:), "F"),
            ("Files Sidebar", sel!(toggleFiles:), "b"),
        ],
    );
    add_submenu(
        &bar,
        mtm,
        "View",
        &[
            ("Bigger", sel!(makeBigger:), "+"),
            ("Smaller", sel!(makeSmaller:), "-"),
            ("Actual Size", sel!(makeNormal:), "0"),
        ],
    );
    bar
}

fn add_submenu(bar: &NSMenu, mtm: MainThreadMarker, title: &str, items: &[(&str, Sel, &str)]) {
    let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(title));
    for (title, action, key) in items {
        unsafe {
            menu.addItemWithTitle_action_keyEquivalent(
                &NSString::from_str(title),
                Some(*action),
                &NSString::from_str(key),
            )
        };
    }
    if let Some((title, action, _)) = items.iter().find(|(.., key)| *key == "+") {
        let same_key = unsafe {
            menu.addItemWithTitle_action_keyEquivalent(
                &NSString::from_str(title),
                Some(*action),
                &NSString::from_str("="),
            )
        };
        same_key.setHidden(true);
        same_key.setAllowsKeyEquivalentWhenHidden(true);
    }
    let item = NSMenuItem::new(mtm);
    item.setSubmenu(Some(&menu));
    bar.addItem(&item);
}
