// Pinch: Cmd + mouse wheel -> trackpad pinch-zoom gesture, as a menu bar app.
// Build and install: ./build.sh   (the app needs Accessibility permission)
#![allow(non_upper_case_globals)]
#![cfg_attr(test, allow(dead_code))]
use std::ffi::{c_char, c_void, CString};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering::SeqCst};
use std::sync::{Mutex, OnceLock};
use std::{thread, time::Duration};

type Ref = *mut c_void; // CoreFoundation object
type Id = *mut c_void; // Objective-C object, class or selector

const SESSION_TAP: u32 = 1;
const SCROLL_WHEEL: u32 = 22;
const TAP_DISABLED_BY_TIMEOUT: u32 = 0xFFFF_FFFE;
const TAP_DISABLED_BY_USER: u32 = 0xFFFF_FFFF;
const FLAG_COMMAND: u64 = 1 << 20;
const SCROLL_IS_CONTINUOUS: u32 = 88; // set for trackpads, which already zoom natively
const SCROLL_POINT_DELTA_Y: u32 = 96;

#[repr(C)]
#[derive(Clone, Copy)]
struct Rect(f64, f64, f64, f64);
#[repr(C)]
#[derive(Clone, Copy)]
struct Size(f64, f64);

#[link(name = "CoreGraphics", kind = "framework")]
#[link(name = "CoreFoundation", kind = "framework")]
#[link(name = "ApplicationServices", kind = "framework")]
#[link(name = "AppKit", kind = "framework")]
#[link(name = "ServiceManagement", kind = "framework")]
#[link(name = "objc")]
extern "C" {
    static kCFRunLoopCommonModes: Ref;
    static kCFBooleanTrue: Ref;
    static kAXTrustedCheckOptionPrompt: Ref;
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: Ref) -> bool;
    fn CGEventCreate(source: Ref) -> Ref;
    fn CGEventSetType(event: Ref, kind: u32);
    fn CGEventSetIntegerValueField(event: Ref, field: u32, value: i64);
    fn CGEventGetIntegerValueField(event: Ref, field: u32) -> i64;
    fn CGEventSetDoubleValueField(event: Ref, field: u32, value: f64);
    fn CGEventGetFlags(event: Ref) -> u64;
    fn CGEventPost(tap: u32, event: Ref);
    fn CGEventTapCreate(
        tap: u32,
        place: u32,
        options: u32,
        mask: u64,
        callback: extern "C" fn(Ref, u32, Ref, Ref) -> Ref,
        user: Ref,
    ) -> Ref;
    fn CGEventTapEnable(tap: Ref, enable: bool);
    fn CFMachPortCreateRunLoopSource(allocator: Ref, port: Ref, order: isize) -> Ref;
    fn CFRunLoopGetMain() -> Ref;
    fn CFRunLoopAddSource(run_loop: Ref, source: Ref, mode: Ref);
    fn CFRelease(object: Ref);
    fn objc_getClass(name: *const c_char) -> Id;
    fn sel_registerName(name: *const c_char) -> Id;
    fn objc_msgSend();
    fn objc_allocateClassPair(superclass: Id, name: *const c_char, extra: usize) -> Id;
    fn objc_registerClassPair(class: Id);
    fn class_addMethod(class: Id, sel: Id, imp: *const c_void, types: *const c_char) -> bool;
}

// Objective-C message send: msg!(ReturnType; object, "selector:", arg => ArgType, ...)
macro_rules! msg {
    ($ret:ty; $obj:expr, $sel:expr $(, $arg:expr => $t:ty)*) => {{
        let f: unsafe extern "C" fn(Id, Id $(, $t)*) -> $ret =
            std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        f($obj, sel($sel) $(, $arg)*)
    }};
}

fn cls(name: &str) -> Id {
    let c = CString::new(name).unwrap();
    unsafe { objc_getClass(c.as_ptr()) }
}
fn sel(name: &str) -> Id {
    let c = CString::new(name).unwrap();
    unsafe { sel_registerName(c.as_ptr()) }
}
fn ns(text: &str) -> Id {
    let c = CString::new(text).unwrap();
    unsafe { msg!(Id; cls("NSString"), "stringWithUTF8String:", c.as_ptr() => *const c_char) }
}

static TAP: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static PENDING: Mutex<f64> = Mutex::new(0.0); // zoom scrolled but not yet posted
static ANIMATOR: OnceLock<thread::Thread> = OnceLock::new();

static ENABLED: AtomicBool = AtomicBool::new(true);
static REVERSE: AtomicBool = AtomicBool::new(false);
static SPEED: AtomicU64 = AtomicU64::new(0); // f64 bits: zoom per scrolled point
static GLIDE: AtomicU64 = AtomicU64::new(0); // f64 bits: 0 = each click lands at once, 1 = longest glide

static ENABLED_ITEM: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static ENABLED_BOX: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static STATUS_BUTTON: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static WINDOW: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static DELEGATE: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static GRID: AtomicPtr<c_void> = AtomicPtr::new(null_mut());

fn getf(a: &AtomicU64) -> f64 {
    f64::from_bits(a.load(SeqCst))
}
fn setf(a: &AtomicU64, v: f64) {
    a.store(v.to_bits(), SeqCst)
}

// ---------- zoom engine ----------

// Zoom to post this frame. The small tail goes out whole so the gesture can end.
fn next_step(pending: f64, glide: f64) -> f64 {
    if pending.abs() < 0.003 { pending } else { pending * (1.0 - 0.94 * glide) }
}

fn animate() {
    loop {
        thread::park();
        if *PENDING.lock().unwrap() == 0.0 {
            continue;
        }
        post_zoom(0.0, 1);
        let mut idle = 0;
        while idle < 6 {
            // end the gesture after ~100 ms with nothing left to zoom
            thread::sleep(Duration::from_millis(16));
            let step = {
                let mut p = PENDING.lock().unwrap();
                let s = next_step(*p, getf(&GLIDE));
                *p -= s;
                s
            };
            if step == 0.0 {
                idle += 1;
            } else {
                idle = 0;
                post_zoom(step, 2);
            }
        }
        post_zoom(0.0, 4);
    }
}

// shortcut: undocumented CGEvent gesture fields, copied from Mac Mouse Fix's TouchSimulator.m; may break in a macOS update.
fn post_zoom(amount: f64, phase: i64) {
    unsafe {
        let e = CGEventCreate(null_mut());
        CGEventSetType(e, 29); // NSEventTypeGesture
        CGEventSetIntegerValueField(e, 110, 8); // kIOHIDEventTypeZoom
        CGEventSetIntegerValueField(e, 132, phase); // 1 began, 2 changed, 4 ended
        CGEventSetDoubleValueField(e, 113, amount);
        CGEventPost(SESSION_TAP, e);
        CFRelease(e);
    }
}

extern "C" fn on_event(_proxy: Ref, kind: u32, event: Ref, _user: Ref) -> Ref {
    unsafe {
        if kind == TAP_DISABLED_BY_TIMEOUT || kind == TAP_DISABLED_BY_USER {
            CGEventTapEnable(TAP.load(SeqCst), true);
            return event;
        }
        if !ENABLED.load(SeqCst)
            || kind != SCROLL_WHEEL
            || CGEventGetFlags(event) & FLAG_COMMAND == 0
            || CGEventGetIntegerValueField(event, SCROLL_IS_CONTINUOUS) != 0
        {
            return event;
        }
        let direction = if REVERSE.load(SeqCst) { 1.0 } else { -1.0 };
        let delta = CGEventGetIntegerValueField(event, SCROLL_POINT_DELTA_Y) as f64;
        *PENDING.lock().unwrap() += delta * getf(&SPEED) * direction;
        if let Some(t) = ANIMATOR.get() {
            t.unpark();
        }
        null_mut() // swallow the scroll
    }
}

// Waits for the user to grant Accessibility, then starts intercepting scroll events.
fn start_tap_when_trusted() {
    unsafe {
        while !AXIsProcessTrusted() {
            thread::sleep(Duration::from_secs(2));
        }
        // interface changes must happen on the main thread
        msg!((); DELEGATE.load(SeqCst), "performSelectorOnMainThread:withObject:waitUntilDone:",
            sel("refreshPermission:") => Id, null_mut() => Id, false => bool);
        let tap = CGEventTapCreate(SESSION_TAP, 0, 0, 1 << SCROLL_WHEEL, on_event, null_mut());
        if tap.is_null() {
            eprintln!("Pinch: could not create the event tap");
            return;
        }
        TAP.store(tap, SeqCst);
        let source = CFMachPortCreateRunLoopSource(null_mut(), tap, 0);
        CFRunLoopAddSource(CFRunLoopGetMain(), source, kCFRunLoopCommonModes);
    }
}

// ---------- settings ----------

unsafe fn defaults() -> Id {
    msg!(Id; cls("NSUserDefaults"), "standardUserDefaults")
}

unsafe fn load_settings() {
    let d = defaults();
    let speed = msg!(f64; d, "doubleForKey:", ns("speed") => Id);
    setf(&SPEED, if speed > 0.0 { speed } else { 0.005 });
    let has_glide = !msg!(Id; d, "objectForKey:", ns("glide") => Id).is_null();
    setf(&GLIDE, if has_glide { msg!(f64; d, "doubleForKey:", ns("glide") => Id) } else { 0.75 });
    ENABLED.store(!msg!(bool; d, "boolForKey:", ns("disabled") => Id), SeqCst);
    REVERSE.store(msg!(bool; d, "boolForKey:", ns("reverse") => Id), SeqCst);
}

unsafe fn set_enabled(on: bool) {
    ENABLED.store(on, SeqCst);
    msg!((); defaults(), "setBool:forKey:", !on => bool, ns("disabled") => Id);
    msg!((); ENABLED_ITEM.load(SeqCst), "setState:", on as isize => isize);
    msg!((); ENABLED_BOX.load(SeqCst), "setState:", on as isize => isize);
    msg!((); STATUS_BUTTON.load(SeqCst), "setAppearsDisabled:", !on => bool);
}

// ---------- interface ----------

extern "C" fn toggle_enabled(_this: Id, _sel: Id, _sender: Id) {
    unsafe { set_enabled(!ENABLED.load(SeqCst)) }
}

extern "C" fn show_settings(_this: Id, _sel: Id, _sender: Id) {
    unsafe {
        let app = msg!(Id; cls("NSApplication"), "sharedApplication");
        msg!((); app, "activateIgnoringOtherApps:", true => bool);
        msg!((); WINDOW.load(SeqCst), "makeKeyAndOrderFront:", null_mut() => Id);
    }
}

// Shows the warning rows only while macOS has not yet let the app read and post scroll events.
extern "C" fn refresh_permission(_this: Id, _sel: Id, _sender: Id) {
    unsafe {
        let ok = AXIsProcessTrusted();
        let grid = GRID.load(SeqCst);
        for row in 0..2 {
            msg!((); msg!(Id; grid, "rowAtIndex:", row => isize), "setHidden:", ok => bool);
        }
        let fit = msg!(Size; grid, "fittingSize");
        msg!((); WINDOW.load(SeqCst), "setContentSize:", Size(fit.0 + 40.0, fit.1 + 40.0) => Size);
    }
}

extern "C" fn open_accessibility(_this: Id, _sel: Id, _sender: Id) {
    unsafe {
        let url = msg!(Id; cls("NSURL"), "URLWithString:",
            ns("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility") => Id);
        msg!(bool; msg!(Id; cls("NSWorkspace"), "sharedWorkspace"), "openURL:", url => Id);
    }
}

// Opening the app again from Finder shows the settings window.
extern "C" fn reopen(this: Id, sel: Id, sender: Id, _visible: bool) -> bool {
    show_settings(this, sel, sender);
    true
}

// One action for every control in the settings window; the control's tag says which one.
extern "C" fn changed(_this: Id, _sel: Id, sender: Id) {
    unsafe {
        let d = defaults();
        let on = msg!(isize; sender, "state") == 1;
        match msg!(isize; sender, "tag") {
            1 => set_enabled(on),
            2 => {
                REVERSE.store(on, SeqCst);
                msg!((); d, "setBool:forKey:", on => bool, ns("reverse") => Id);
            }
            3 => {
                let v = msg!(f64; sender, "doubleValue");
                setf(&SPEED, v);
                msg!((); d, "setDouble:forKey:", v => f64, ns("speed") => Id);
            }
            4 => {
                let v = msg!(f64; sender, "doubleValue");
                setf(&GLIDE, v);
                msg!((); d, "setDouble:forKey:", v => f64, ns("glide") => Id);
            }
            _ => {
                let service = msg!(Id; cls("SMAppService"), "mainAppService");
                let action = if on { "registerAndReturnError:" } else { "unregisterAndReturnError:" };
                msg!(bool; service, action, null_mut() => Id);
                // show what macOS actually did, in case it refused
                let registered = msg!(isize; service, "status") == 1;
                msg!((); sender, "setState:", registered as isize => isize);
            }
        }
    }
}

unsafe fn menu_item(menu: Id, title: &str, action: &str, key: &str, target: Id) -> Id {
    let item = msg!(Id; menu, "addItemWithTitle:action:keyEquivalent:",
        ns(title) => Id, sel(action) => Id, ns(key) => Id);
    msg!((); item, "setTarget:", target => Id);
    item
}

unsafe fn label(text: &str) -> Id {
    msg!(Id; cls("NSTextField"), "labelWithString:", ns(text) => Id)
}

unsafe fn checkbox(title: &str, tag: isize, on: bool, target: Id) -> Id {
    let b = msg!(Id; cls("NSButton"), "checkboxWithTitle:target:action:",
        ns(title) => Id, target => Id, sel("changed:") => Id);
    msg!((); b, "setTag:", tag => isize);
    msg!((); b, "setState:", on as isize => isize);
    b
}

unsafe fn slider(value: f64, min: f64, max: f64, tag: isize, target: Id) -> Id {
    let s = msg!(Id; cls("NSSlider"), "sliderWithValue:minValue:maxValue:target:action:",
        value => f64, min => f64, max => f64, target => Id, sel("changed:") => Id);
    msg!((); s, "setTag:", tag => isize);
    let width = msg!(Id; msg!(Id; s, "widthAnchor"), "constraintEqualToConstant:", 220.0 => f64);
    msg!((); width, "setActive:", true => bool);
    s
}

unsafe fn array(items: &[Id]) -> Id {
    msg!(Id; cls("NSArray"), "arrayWithObjects:count:", items.as_ptr() => *const Id, items.len() => usize)
}

unsafe fn build_status_item(this: Id) {
    let bar = msg!(Id; cls("NSStatusBar"), "systemStatusBar");
    let item = msg!(Id; bar, "statusItemWithLength:", -1.0 => f64); // variable length
    msg!(Id; item, "retain");
    let button = msg!(Id; item, "button");
    let path = msg!(Id; msg!(Id; cls("NSBundle"), "mainBundle"), "pathForResource:ofType:",
        ns("MenuIcon") => Id, ns("png") => Id);
    let image = msg!(Id; msg!(Id; cls("NSImage"), "alloc"), "initWithContentsOfFile:", path => Id);
    msg!((); image, "setSize:", Size(18.0, 18.0) => Size);
    msg!((); image, "setTemplate:", true => bool); // macOS tints it for light and dark menu bars
    msg!((); button, "setImage:", image => Id);
    STATUS_BUTTON.store(button, SeqCst);

    let menu = msg!(Id; cls("NSMenu"), "new");
    ENABLED_ITEM.store(menu_item(menu, "Zoom with ⌘ Scroll", "toggleEnabled:", "", this), SeqCst);
    msg!((); menu, "addItem:", msg!(Id; cls("NSMenuItem"), "separatorItem") => Id);
    menu_item(menu, "Settings…", "showSettings:", ",", this);
    menu_item(menu, "Quit Pinch", "terminate:", "q", null_mut());
    msg!((); item, "setMenu:", menu => Id);
}

// The app has no Dock icon or visible menu bar, but this makes Cmd+W and Cmd+Q work in the settings window.
unsafe fn build_main_menu(app: Id) {
    let bar = msg!(Id; cls("NSMenu"), "new");
    let holder = msg!(Id; bar, "addItemWithTitle:action:keyEquivalent:",
        ns("") => Id, null_mut() => Id, ns("") => Id);
    let sub = msg!(Id; cls("NSMenu"), "new");
    menu_item(sub, "Close Window", "performClose:", "w", null_mut());
    menu_item(sub, "Quit Pinch", "terminate:", "q", null_mut());
    msg!((); holder, "setSubmenu:", sub => Id);
    msg!((); app, "setMainMenu:", bar => Id);
}

unsafe fn build_window(this: Id) {
    let win = msg!(Id; msg!(Id; cls("NSWindow"), "alloc"),
        "initWithContentRect:styleMask:backing:defer:",
        Rect(0.0, 0.0, 400.0, 200.0) => Rect, 3 => usize, 2 => usize, false => bool); // titled + closable
    msg!((); win, "setTitle:", ns("Pinch") => Id);
    msg!((); win, "setReleasedWhenClosed:", false => bool);
    WINDOW.store(win, SeqCst);

    let enabled = checkbox("Zoom with ⌘ + scroll wheel", 1, ENABLED.load(SeqCst), this);
    ENABLED_BOX.store(enabled, SeqCst);
    let service = msg!(Id; cls("SMAppService"), "mainAppService");
    let at_login = msg!(isize; service, "status") == 1;
    let empty = msg!(Id; cls("NSGridCell"), "emptyContentView");
    let warning = msg!(Id; cls("NSImageView"), "imageViewWithImage:",
        msg!(Id; cls("NSImage"), "imageWithSystemSymbolName:accessibilityDescription:",
            ns("exclamationmark.triangle.fill") => Id, ns("Warning") => Id) => Id);
    msg!((); warning, "setContentTintColor:", msg!(Id; cls("NSColor"), "systemYellowColor") => Id);
    let grant = msg!(Id; cls("NSButton"), "buttonWithTitle:target:action:",
        ns("Open Accessibility Settings…") => Id, this => Id, sel("openAccessibility:") => Id);
    let rows = array(&[
        array(&[warning, label("Pinch needs Accessibility access to zoom.")]),
        array(&[empty, grant]),
        array(&[label("Zoom:"), enabled]),
        array(&[empty, checkbox("Reverse direction", 2, REVERSE.load(SeqCst), this)]),
        array(&[label("Speed:"), slider(getf(&SPEED), 0.001, 0.015, 3, this)]),
        array(&[label("Smoothness:"), slider(getf(&GLIDE), 0.0, 1.0, 4, this)]),
        array(&[label("Startup:"), checkbox("Open at login", 5, at_login, this)]),
    ]);
    let grid = msg!(Id; cls("NSGridView"), "gridViewWithViews:", rows => Id);
    msg!((); grid, "setRowSpacing:", 12.0 => f64);
    msg!((); grid, "setColumnSpacing:", 8.0 => f64);
    msg!((); grid, "setRowAlignment:", 2 => isize); // first baseline
    msg!((); msg!(Id; grid, "columnAtIndex:", 0 => isize), "setXPlacement:", 3 => isize); // labels right-aligned
    msg!((); grid, "setTranslatesAutoresizingMaskIntoConstraints:", false => bool);

    let content = msg!(Id; win, "contentView");
    msg!((); content, "addSubview:", grid => Id);
    for (anchor, inset) in [("topAnchor", 20.0), ("leadingAnchor", 20.0), ("trailingAnchor", -20.0), ("bottomAnchor", -20.0)] {
        // pinned on all four sides, so the window sizes itself to fit the grid
        let c = msg!(Id; msg!(Id; grid, anchor), "constraintEqualToAnchor:constant:",
            msg!(Id; content, anchor) => Id, inset => f64);
        msg!((); c, "setActive:", true => bool);
    }
    GRID.store(grid, SeqCst);
    refresh_permission(this, null_mut(), null_mut()); // also sizes the window to the grid
    msg!((); win, "center");
}

extern "C" fn did_finish(this: Id, _sel: Id, _note: Id) {
    unsafe {
        load_settings();
        build_main_menu(msg!(Id; cls("NSApplication"), "sharedApplication"));
        build_status_item(this);
        build_window(this);
        set_enabled(ENABLED.load(SeqCst));
        DELEGATE.store(this, SeqCst);

        let d = defaults();
        // first launch, or permission missing: show the window so the user sees what is needed
        if !msg!(bool; d, "boolForKey:", ns("launched") => Id) || !AXIsProcessTrusted() {
            msg!((); d, "setBool:forKey:", true => bool, ns("launched") => Id);
            show_settings(this, null_mut(), null_mut());
        }

        // Shows the system "grant Accessibility" prompt if the app is not trusted yet.
        let options = msg!(Id; cls("NSDictionary"), "dictionaryWithObject:forKey:",
            kCFBooleanTrue => Id, kAXTrustedCheckOptionPrompt => Id);
        AXIsProcessTrustedWithOptions(options);

        ANIMATOR.set(thread::spawn(animate).thread().clone()).ok();
        thread::spawn(start_tap_when_trusted);
    }
}

fn main() {
    unsafe {
        let class = objc_allocateClassPair(cls("NSObject"), c"PinchDelegate".as_ptr(), 0);
        let actions: [(&str, extern "C" fn(Id, Id, Id)); 6] = [
            ("refreshPermission:", refresh_permission),
            ("openAccessibility:", open_accessibility),
            ("applicationDidFinishLaunching:", did_finish),
            ("toggleEnabled:", toggle_enabled),
            ("showSettings:", show_settings),
            ("changed:", changed),
        ];
        for (name, imp) in actions {
            class_addMethod(class, sel(name), imp as *const c_void, c"v@:@".as_ptr());
        }
        class_addMethod(class, sel("applicationShouldHandleReopen:hasVisibleWindows:"),
            reopen as *const c_void, c"B@:@B".as_ptr());
        objc_registerClassPair(class);

        let app = msg!(Id; cls("NSApplication"), "sharedApplication");
        msg!((); app, "setDelegate:", msg!(Id; class, "new") => Id);
        msg!((); app, "run");
    }
}

#[test]
fn zoom_drains_to_zero_at_every_smoothness() {
    for glide in [0.0, 0.75, 1.0] {
        let (mut pending, mut frames) = (1.0, 0);
        while pending != 0.0 {
            pending -= next_step(pending, glide);
            frames += 1;
            assert!(frames < 1000, "never finished at glide {glide}");
        }
    }
}
