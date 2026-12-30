use std::path::{Path, PathBuf};

use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSAlertSecondButtonReturn, NSAlertStyle, NSModalResponseOK,
    NSSavePanel,
};
use objc2_foundation::{NSArray, NSString, NSURL};

use super::files::{Ask, Unsaved};
use crate::core::workspace::EXTENSIONS;

pub struct Alerts(pub MainThreadMarker);

impl Alerts {
    fn show(&self, title: &str, text: &str, buttons: &[&str]) -> isize {
        let alert = NSAlert::new(self.0);
        alert.setAlertStyle(NSAlertStyle::Warning);
        alert.setMessageText(&NSString::from_str(title));
        alert.setInformativeText(&NSString::from_str(text));
        for title in buttons {
            alert.addButtonWithTitle(&NSString::from_str(title));
        }
        alert.runModal()
    }
}

impl Ask for Alerts {
    fn about_unsaved(&self, name: &str) -> Unsaved {
        let title = format!("Save changes to “{name}”?");
        let text = "Your changes will be lost if you do not save them.";
        match self.show(&title, text, &["Save", "Cancel", "Don’t Save"]) {
            answer if answer == NSAlertFirstButtonReturn => Unsaved::Save,
            answer if answer == NSAlertSecondButtonReturn => Unsaved::Cancel,
            _ => Unsaved::Discard,
        }
    }

    fn whether_to_reload(&self, name: &str) -> bool {
        let title = format!("“{name}” was changed by another program");
        let text = "You also have unsaved changes. Reloading replaces them with the version on disk.";
        self.show(&title, text, &["Keep My Changes", "Reload"]) == NSAlertSecondButtonReturn
    }

    fn whether_to_overwrite(&self, name: &str) -> bool {
        let title = format!("“{name}” was changed by another program");
        let text = "Saving replaces the version on disk with yours.";
        self.show(&title, text, &["Cancel", "Replace"]) == NSAlertSecondButtonReturn
    }

    fn where_to_save(&self, usual: &Path) -> Option<PathBuf> {
        let panel = NSSavePanel::savePanel(self.0);
        let types: Vec<_> = EXTENSIONS.into_iter().map(NSString::from_str).collect();
        #[allow(deprecated)]
        panel.setAllowedFileTypes(Some(&NSArray::from_retained_slice(&types)));
        if let (Some(folder), Some(name)) = (usual.parent(), usual.file_name()) {
            let folder = NSString::from_str(&folder.to_string_lossy());
            panel.setDirectoryURL(Some(&NSURL::fileURLWithPath_isDirectory(&folder, true)));
            panel.setNameFieldStringValue(&NSString::from_str(&name.to_string_lossy()));
        }
        if panel.runModal() != NSModalResponseOK {
            return None;
        }
        let path = panel.URL()?.path()?;
        Some(PathBuf::from(path.to_string()))
    }

    fn show_error(&self, title: &str, reason: &str) {
        let mut reason = reason.to_owned();
        if let Some(first) = reason.get(..1) {
            reason = first.to_uppercase() + &reason[1..];
        }
        self.show(title, &format!("{}.", reason.trim_end_matches('.')), &["OK"]);
    }
}
