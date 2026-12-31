use block2::RcBlock;
use objc2::{
    msg_send,
    rc::Retained,
    runtime::{AnyClass, AnyObject},
};
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSBundle, NSError, NSString, NSURL, ns_string};

const APP: &str = "local.md-viewer";

pub trait Opener {
    fn can_take(&self) -> bool;
    fn take(&self, done: fn());
}

pub struct Finder;

impl Opener for Finder {
    fn can_take(&self) -> bool {
        app().is_some() && !is_ours()
    }

    fn take(&self, done: fn()) {
        let (Some(app), Some(kind)) = (app(), markdown()) else {
            return;
        };
        let done = RcBlock::new(move |_: *mut NSError| done());
        let _: () = unsafe {
            msg_send![
                &*NSWorkspace::sharedWorkspace(),
                setDefaultApplicationAtURL: &*app,
                toOpenContentType: &*kind,
                completionHandler: &*done
            ]
        };
    }
}

fn app() -> Option<Retained<NSURL>> {
    let own = NSBundle::mainBundle().bundleURL();
    let is_app = own.pathExtension().is_some_and(|kind| kind.to_string() == "app");
    if is_app {
        return Some(own);
    }
    NSWorkspace::sharedWorkspace().URLForApplicationWithBundleIdentifier(&NSString::from_str(APP))
}

fn markdown() -> Option<Retained<AnyObject>> {
    let class = AnyClass::get(c"UTType")?;
    unsafe { msg_send![class, typeWithIdentifier: ns_string!("net.daringfireball.markdown")] }
}

fn is_ours() -> bool {
    let current: Option<Retained<NSURL>> = markdown().and_then(|kind| unsafe {
        msg_send![&*NSWorkspace::sharedWorkspace(), URLForApplicationToOpenContentType: &*kind]
    });
    let bundle = current.and_then(|app| NSBundle::bundleWithURL(&app));
    let name = bundle.and_then(|bundle| bundle.bundleIdentifier());
    name.is_some_and(|name| name.to_string() == APP)
}
