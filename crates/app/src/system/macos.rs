//! The parts of a Mac program that winit leaves out: opening files from the Finder, asking before quitting with Cmd+Q, and
//! a menu bar with «Edición», without which Cmd+A, Cmd+C and Cmd+V do nothing in the dialogs to open and save.
#![allow(unsafe_code)]
use super::Requests;
use crate::i18n::t;
use objc2::{
    MainThreadMarker, MainThreadOnly, ffi,
    rc::Retained,
    runtime::{AnyClass, AnyObject, Imp, Sel},
    sel,
};
use objc2_app_kit::{
    NSApplication, NSApplicationTerminateReply, NSApplicationWillFinishLaunchingNotification,
    NSEventModifierFlags, NSMenu, NSMenuItem,
};
use objc2_foundation::{NSArray, NSNotification, NSNotificationCenter, NSString, NSURL};
use std::{path::PathBuf, ptr::NonNull};

/// Listens to the Finder and to the order to quit. Call it before the event loop runs: a file opened with a double click
/// arrives while the program starts.
pub fn listen() {
    let ready = block2::RcBlock::new(|_: NonNull<NSNotification>| {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let app = NSApplication::sharedApplication(mtm);
        let Some(delegate) = app.delegate() else { return };
        let object: &AnyObject = delegate.as_ref();
        answer(object.class());
        // The application asks its delegate only once what it can answer.
        app.setDelegate(None);
        app.setDelegate(Some(&delegate));
    });
    // SAFETY: the block captures nothing, and the notification is posted in the main thread.
    let observer = unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(NSApplicationWillFinishLaunchingNotification),
            None,
            None,
            &ready,
        )
    };
    // For as long as the program runs.
    std::mem::forget(observer);
}

/// Teaches a class of delegate to open files and to say whether the program may quit. winit looks for its own delegate and
/// stops if it is replaced, so its class gets the two methods it does not have.
fn answer(class: &AnyClass) {
    let class = std::ptr::from_ref(class).cast_mut();
    // SAFETY: the functions have the arguments and the result that the encodings say, which are the ones of
    // `NSApplicationDelegate`. A class that already had a method keeps it.
    unsafe {
        let open: extern "C-unwind" fn(&AnyObject, Sel, &NSApplication, &NSArray<NSURL>) = open_urls;
        let quit: extern "C-unwind" fn(&AnyObject, Sel, &AnyObject) -> NSApplicationTerminateReply =
            should_terminate;
        let open = std::mem::transmute::<*const (), Imp>(open as *const ());
        let quit = std::mem::transmute::<*const (), Imp>(quit as *const ());
        ffi::class_addMethod(class, sel!(application:openURLs:), open, c"v@:@@".as_ptr());
        ffi::class_addMethod(class, sel!(applicationShouldTerminate:), quit, c"Q@:@".as_ptr());
    }
}

extern "C-unwind" fn open_urls(_: &AnyObject, _: Sel, _: &NSApplication, urls: &NSArray<NSURL>) {
    let files = urls.iter().filter(|u| u.isFileURL()).filter_map(|u| u.path());
    Requests::shared().open(files.map(|p| p.to_string().into()).collect());
}

extern "C-unwind" fn should_terminate(_: &AnyObject, _: Sel, _: &AnyObject) -> NSApplicationTerminateReply {
    if Requests::shared().may_quit() {
        return NSApplicationTerminateReply::TerminateNow;
    }
    // The question has to be seen, also when the order comes from the Dock with the window put away.
    if let Some(mtm) = MainThreadMarker::new() {
        let app = NSApplication::sharedApplication(mtm);
        app.unhide(None);
        for w in app.windows().iter().filter(|w| w.isMiniaturized()) {
            w.deminiaturize(None);
        }
        app.activate();
    }
    NSApplicationTerminateReply::TerminateCancel
}

/// See [`super::composed`].
pub(super) fn composed(p: PathBuf) -> PathBuf {
    match p.to_str() {
        Some(s) if !s.is_ascii() => {
            NSString::from_str(s).precomposedStringWithCanonicalMapping().to_string().into()
        }
        _ => p,
    }
}

/// Puts the menu bar of the program in place of the one of winit.
pub fn menu() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let app = NSApplication::sharedApplication(mtm);
    let cmd = NSEventModifierFlags::Command;
    let name = ve_core::APP_NAME;
    let item = |title: &str, action: Option<Sel>, key: &str| {
        let (title, key) = (NSString::from_str(title), NSString::from_str(key));
        // SAFETY: the actions are methods of the application, its windows and its text fields.
        unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &title, action, &key)
        }
    };
    let bar = NSMenu::new(mtm);
    let menu = |title: &str, items: &[Retained<NSMenuItem>]| {
        let m = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(title));
        items.iter().for_each(|i| m.addItem(i));
        let holder = item(title, None, "");
        holder.setSubmenu(Some(&m));
        bar.addItem(&holder);
        m
    };
    let line = || NSMenuItem::separatorItem(mtm);

    let services = NSMenu::new(mtm);
    let services_item = item(t("mac.services"), None, "");
    services_item.setSubmenu(Some(&services));
    let others = item(t("mac.hide_others"), Some(sel!(hideOtherApplications:)), "h");
    others.setKeyEquivalentModifierMask(cmd | NSEventModifierFlags::Option);
    menu(
        name,
        &[
            item(&format!("{} {name}", t("mac.about")), Some(sel!(orderFrontStandardAboutPanel:)), ""),
            line(),
            services_item,
            line(),
            item(&format!("{} {name}", t("mac.hide")), Some(sel!(hide:)), "h"),
            others,
            item(t("mac.show_all"), Some(sel!(unhideAllApplications:)), ""),
            line(),
            item(&format!("{} {name}", t("mac.quit")), Some(sel!(terminate:)), "q"),
        ],
    );
    // For the text fields of the system. The window of the program has its own.
    menu(
        t("mac.edit"),
        &[
            item(t("mac.cut"), Some(sel!(cut:)), "x"),
            item(t("mac.copy"), Some(sel!(copy:)), "c"),
            item(t("mac.paste"), Some(sel!(paste:)), "v"),
            item(t("mac.select_all"), Some(sel!(selectAll:)), "a"),
        ],
    );
    let windows = menu(
        t("mac.window"),
        &[
            item(t("mac.minimize"), Some(sel!(performMiniaturize:)), "m"),
            item(t("mac.zoom"), Some(sel!(performZoom:)), ""),
        ],
    );
    app.setMainMenu(Some(&bar));
    app.setServicesMenu(Some(&services));
    app.setWindowsMenu(Some(&windows));
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2::{AnyThread, define_class, msg_send, runtime::NSObject};

    define_class!(
        // SAFETY: a plain object, without anything to drop.
        #[unsafe(super(NSObject))]
        #[name = "MontajeTestDelegate"]
        struct Delegate;
    );

    /// As AppKit asks it, with a delegate that, like the one of winit, knows nothing of files or of quitting.
    #[test]
    fn the_system_can_open_files_and_cannot_quit_over_unsaved_work() {
        let delegate: Retained<Delegate> = unsafe { msg_send![Delegate::alloc(), init] };
        let object: &AnyObject = delegate.as_ref();
        let knows = |s: Sel| object.class().responds_to(s);
        assert!(!knows(sel!(application:openURLs:)) && !knows(sel!(applicationShouldTerminate:)));
        answer(object.class());

        let path = "/no/Mi año álbum.montaje";
        let urls = NSArray::from_retained_slice(&[NSURL::fileURLWithPath(&NSString::from_str(path))]);
        let requests = Requests::shared();
        let ask = || -> NSApplicationTerminateReply {
            unsafe { msg_send![object, applicationShouldTerminate: object] }
        };
        let _: () = unsafe { msg_send![object, application: object, openURLs: &*urls] };
        let (files, quit) = requests.take();
        let files: Vec<_> = files.into_iter().map(super::super::composed).collect();
        assert_eq!((files, quit), (vec![path.into()], false));

        assert_eq!(ask(), NSApplicationTerminateReply::TerminateNow);
        requests.set_unsaved(true);
        assert_eq!(ask(), NSApplicationTerminateReply::TerminateCancel);
        assert_eq!(requests.take(), (vec![], true), "and the window is told, to ask the user");
        requests.set_unsaved(false);
    }
}
