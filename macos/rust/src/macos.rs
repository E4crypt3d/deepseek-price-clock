//! The macOS app shell: menu bar item, popup window, timers, settings and
//! launch-at-login.

use std::cell::UnsafeCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use objc2::rc::Retained;
use objc2::runtime::NSObjectProtocol;
use objc2::{define_class, msg_send, sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAppearanceNameDarkAqua, NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate,
    NSBackingStoreType, NSColor, NSImage, NSScreen, NSStatusWindowLevel, NSWindow,
    NSWindowStyleMask, NSWorkspace,
};
use objc2_foundation::{
    NSDate, NSNotification, NSObject, NSPoint, NSRect, NSSize, NSString, NSTimeZone, NSTimer,
    NSUserDefaults, NSURL,
};
#[allow(deprecated)]
use objc2_foundation::{
    NSUserNotification, NSUserNotificationCenter, NSUserNotificationDefaultSoundName,
};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::draw::{layout, load_image, CardView, Fonts, Plan};
use deepseek_price_clock_macos::model::{
    build_model, now_secs, refresh_delay_ms, Action, Model, Zone,
};
use deepseek_price_clock_macos::pricing::{self, Kind};
use deepseek_price_clock_macos::update;

const APP_NAME: &str = "DeepSeek Price Clock";
const LABEL: &str = "com.e4crypt3d.deepseek-price-clock";
const PRICING_URL: &str = "https://api-docs.deepseek.com/quick_start/pricing";
const GITHUB_URL: &str = "https://github.com/E4crypt3d";
const REFRESH_CAP_MS: i64 = 20_000;
const POPUP_INTERVAL: f64 = 1.0;
const TRAY_MASK: &[u8] = include_bytes!("../assets/deepseek-36.mask");
const TRAY_SIZE: usize = 36;
const VERSION: &str = env!("CARGO_PKG_VERSION");

pub struct AppCell(UnsafeCell<Option<App>>);
// SAFETY: only touched from the main thread (AppKit + tray events).
unsafe impl Sync for AppCell {}
static APP: AppCell = AppCell(UnsafeCell::new(None));

enum UpdateResult {
    UpToDate,
    Updated { version: String, staged: PathBuf },
    Failed,
}

static UPDATE_RESULT: Mutex<Option<UpdateResult>> = Mutex::new(None);

/// Set while `orderOut` is running, so the synchronous `resignKeyWindow`
/// callback does not do pointless work.
static HIDING: AtomicBool = AtomicBool::new(false);

/// Guards against re-entering `with_app` from AppKit callbacks (for example
/// `terminate` synchronously invoking `applicationWillTerminate`, or
/// `orderOut` invoking `resignKeyWindow`). Nested calls return `None` instead
/// of creating a second `&mut App`, which would be undefined behaviour.
static IN_APP: AtomicBool = AtomicBool::new(false);

struct AppGuard;
impl Drop for AppGuard {
    fn drop(&mut self) {
        IN_APP.store(false, Ordering::SeqCst);
    }
}

pub fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    if IN_APP.swap(true, Ordering::SeqCst) {
        return None;
    }
    let _guard = AppGuard;
    // SAFETY: called on the main thread only, and the guard excludes nesting.
    unsafe { (*APP.0.get()).as_mut().map(f) }
}

struct TimerTargetIvars {
    _private: (),
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DeepSeekClockTimerTarget"]
    #[ivars = TimerTargetIvars]
    struct TimerTarget;

    unsafe impl NSObjectProtocol for TimerTarget {}

    impl TimerTarget {
        #[unsafe(method(trayTick:))]
        fn tray_tick(&self, _timer: &NSTimer) {
            with_app(|app| app.refresh_tray());
        }

        #[unsafe(method(popupTick:))]
        fn popup_tick(&self, _timer: &NSTimer) {
            with_app(|app| app.on_popup_tick());
        }

        #[unsafe(method(updatePoll:))]
        fn update_poll(&self, _timer: &NSTimer) {
            with_app(|app| app.poll_update());
        }
    }
);

impl TimerTarget {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(TimerTargetIvars { _private: () });
        unsafe { msg_send![super(this), init] }
    }
}

struct CardWindowIvars {
    _private: (),
}

define_class!(
    #[unsafe(super(NSWindow))]
    #[thread_kind = MainThreadOnly]
    #[name = "DeepSeekCardWindow"]
    #[ivars = CardWindowIvars]
    struct CardWindow;

    unsafe impl NSObjectProtocol for CardWindow {}

    impl CardWindow {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            true
        }

        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main(&self) -> bool {
            true
        }

        #[unsafe(method(resignKeyWindow))]
        fn resign_key_window(&self) {
            unsafe {
                let _: () = msg_send![super(self), resignKeyWindow];
            }
            if !HIDING.load(Ordering::SeqCst) {
                with_app(|app| app.hide_card());
            }
        }
    }
);

impl CardWindow {
    fn new(mtm: MainThreadMarker, rect: NSRect) -> Retained<Self> {
        let alloc = Self::alloc(mtm).set_ivars(CardWindowIvars { _private: () });
        let window: Retained<Self> = unsafe {
            msg_send![
                super(alloc),
                initWithContentRect: rect,
                styleMask: NSWindowStyleMask::Borderless,
                backing: NSBackingStoreType::Buffered,
                defer: false
            ]
        };
        window
    }
}

struct RateLine {
    name: &'static str,
    off: [&'static str; 3],
    peak: [&'static str; 3],
}

const MODELS: &[RateLine] = &[
    RateLine {
        name: "V4.1 Flash",
        off: ["$0.15", "$0.003", "$0.60"],
        peak: ["$0.30", "$0.006", "$1.20"],
    },
    RateLine {
        name: "V4 Pro",
        off: ["$0.66", "$0.022", "$1.98"],
        peak: ["$1.32", "$0.044", "$3.96"],
    },
];

pub struct App {
    pub(crate) mtm: MainThreadMarker,
    pub(crate) model: Model,
    pub(crate) plan: Plan,
    plan_next_rates: String,
    plan_update_line: String,
    pub(crate) fonts: Fonts,
    pub(crate) github_dark: Option<Retained<NSImage>>,
    pub(crate) github_light: Option<Retained<NSImage>>,
    tray: Option<TrayIcon>,
    window: Retained<CardWindow>,
    view: Retained<CardView>,
    zone: Zone,
    notify: bool,
    twelve_hour: bool,
    dark: bool,
    autostart: bool,
    last_kind: Option<Kind>,
    last_icon: Option<(bool, bool)>,
    shown: bool,
    hiding: bool,
    hover: Option<Action>,
    origin: (f64, f64),
    window_size: (f64, f64),
    hidden_at_ms: i64,
    exe: String,
    timer_target: Retained<TimerTarget>,
    tray_timer: Option<Retained<NSTimer>>,
    popup_timer: Option<Retained<NSTimer>>,
    update_poll_timer: Option<Retained<NSTimer>>,
    /// Tiny header line showing the version and update status.
    update_line: String,
    update_busy: bool,
    /// True when the user asked for this check (or clicked while the
    /// background check was already running), so the result is shown.
    update_manual: bool,
    last_update_check: i64,
}

impl App {
    fn new(mtm: MainThreadMarker) -> Option<App> {
        let fonts = Fonts::new();
        let defaults = NSUserDefaults::standardUserDefaults();
        let notify = defaults
            .objectForKey(&NSString::from_str("Notify"))
            .map(|_| defaults.boolForKey(&NSString::from_str("Notify")))
            .unwrap_or(true);
        let zone = if defaults.integerForKey(&NSString::from_str("Zone")) == 1 {
            Zone::Utc
        } else {
            Zone::Local
        };
        let twelve_hour = defaults.boolForKey(&NSString::from_str("Clock12"));
        let dark = system_is_dark(mtm);
        let exe = current_exe();
        adopt_autostart(&exe);
        let autostart = autostart_enabled();
        let now = now_secs();
        let offset = local_offset_minutes(now);
        let model = build_model(
            now,
            offset,
            zone,
            dark,
            None,
            notify,
            autostart,
            twelve_hour,
        );
        let plan = layout(&model, &fonts);
        let plan_next_rates = model.next_rates.clone();
        let plan_update_line = model.update_line.clone();

        let view = CardView::new(
            mtm,
            NSRect::new(
                NSPoint::new(0.0, 0.0),
                NSSize::new(plan.card_w, plan.card_h),
            ),
        );
        let window = CardWindow::new(
            mtm,
            NSRect::new(
                NSPoint::new(0.0, 0.0),
                NSSize::new(plan.card_w, plan.card_h),
            ),
        );
        window.setOpaque(false);
        window.setBackgroundColor(Some(&NSColor::clearColor()));
        window.setHasShadow(true);
        unsafe { window.setReleasedWhenClosed(false) };
        window.setLevel(NSStatusWindowLevel);
        window.setMovable(false);
        window.setHidesOnDeactivate(false);
        window.setContentView(Some(&view));
        view.setFrame(NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(plan.card_w, plan.card_h),
        ));
        window.orderOut(None);

        let github_dark = load_image(include_bytes!("../assets/github-dark.png"));
        let github_light = load_image(include_bytes!("../assets/github-light.png"));
        let timer_target = TimerTarget::new(mtm);

        TrayIconEvent::set_event_handler(Some(|event: TrayIconEvent| {
            on_tray_event(event);
        }));
        let tray = TrayIconBuilder::new()
            .with_tooltip(format!("{APP_NAME}"))
            .with_icon(tray_icon_for(false, dark)?)
            .with_menu_on_left_click(false)
            .with_menu_on_right_click(false)
            .build()
            .ok();

        let mut app = App {
            mtm,
            model,
            plan,
            plan_next_rates,
            plan_update_line,
            fonts,
            github_dark,
            github_light,
            tray,
            window,
            view,
            zone,
            notify,
            twelve_hour,
            dark,
            autostart,
            last_kind: None,
            last_icon: None,
            shown: false,
            hiding: false,
            hover: None,
            origin: (0.0, 0.0),
            window_size: (0.0, 0.0),
            hidden_at_ms: 0,
            exe,
            timer_target,
            tray_timer: None,
            popup_timer: None,
            update_poll_timer: None,
            update_line: idle_update_line(),
            update_busy: false,
            update_manual: false,
            last_update_check: defaults.integerForKey(&NSString::from_str("LastUpdateCheck"))
                as i64,
        };
        app.window_size = (app.plan.card_w, app.plan.card_h);
        app.refresh_tray();
        Some(app)
    }

    fn refresh_tray(&mut self) {
        let now = now_secs();
        let kind = pricing::kind_at(now);
        let next = pricing::next_switch(now);
        let left = pricing::format_countdown(next.time - now);
        let dark = system_is_dark(self.mtm);
        if dark != self.dark {
            self.dark = dark;
            if self.shown {
                self.refresh_card(true);
            }
        }
        self.autostart = autostart_enabled();
        if !self.update_busy
            && update::check_due(now, self.last_update_check, update::CHECK_INTERVAL_SECS)
        {
            self.start_update_check(false);
        }

        let peak = kind.is_peak();
        if let Some(tray) = &self.tray {
            if self.last_icon != Some((peak, dark)) {
                if let Some(icon) = tray_icon_for(peak, dark) {
                    let _ = tray.set_icon(Some(icon));
                    self.last_icon = Some((peak, dark));
                }
            }
            let _ = tray.set_tooltip(Some(format!(
                "DeepSeek {} · {left} left",
                kind.label().to_lowercase()
            )));
        }

        if let Some(last) = self.last_kind {
            if last != kind && self.notify {
                notify_switch(kind);
            }
        }
        self.last_kind = Some(kind);

        // One-shot adaptive tray timer: 20 s cap, or 50 ms after a flip.
        if let Some(timer) = self.tray_timer.take() {
            timer.invalidate();
        }
        let delay_ms = refresh_delay_ms(now_ms(), next.time, REFRESH_CAP_MS);
        let delay = (delay_ms as f64 / 1000.0).max(0.05);
        let target = &self.timer_target;
        let timer = unsafe {
            NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
                delay,
                target,
                sel!(trayTick:),
                None,
                false,
            )
        };
        self.tray_timer = Some(timer);
    }

    fn on_popup_tick(&mut self) {
        if !self.shown {
            return;
        }
        let dark = system_is_dark(self.mtm);
        if dark != self.dark {
            self.dark = dark;
            self.refresh_tray();
        }
        self.refresh_card(true);
    }

    fn refresh_card(&mut self, keep_origin: bool) -> bool {
        let now = now_secs();
        let offset = local_offset_minutes(now);
        let mut model = build_model(
            now,
            offset,
            self.zone,
            self.dark,
            self.hover,
            self.notify,
            self.autostart,
            self.twelve_hour,
        );
        model.update_line = self.update_line.clone();
        // Card geometry only depends on the wrapped next-rates line and the
        // update line (every other box has fixed dimensions). Keep the layout
        // across ticks that do not change either instead of re-measuring text
        // every second.
        if self.plan_next_rates != model.next_rates || self.plan_update_line != model.update_line {
            self.plan = layout(&model, &self.fonts);
            self.plan_next_rates = model.next_rates.clone();
            self.plan_update_line = model.update_line.clone();
        }
        let new_size = (self.plan.card_w, self.plan.card_h);
        let size_changed = (new_size.0 - self.window_size.0).abs() > 0.01
            || (new_size.1 - self.window_size.1).abs() > 0.01;
        if size_changed {
            if keep_origin && self.shown {
                self.origin.1 += self.window_size.1 - new_size.1;
            }
            self.window_size = new_size;
        }
        self.model = model;

        if !keep_origin || !self.shown {
            self.origin = place_card(&self, self.mtm);
        }
        if size_changed || !self.shown {
            self.window.setFrame_display(
                NSRect::new(
                    NSPoint::new(self.origin.0, self.origin.1),
                    NSSize::new(new_size.0, new_size.1),
                ),
                false,
            );
            self.view.setFrame(NSRect::new(
                NSPoint::new(0.0, 0.0),
                NSSize::new(new_size.0, new_size.1),
            ));
        }
        self.view.setNeedsDisplay(true);

        if !self.shown {
            self.window.makeKeyAndOrderFront(None);
            let ns_app = NSApplication::sharedApplication(self.mtm);
            #[allow(deprecated)]
            ns_app.activateIgnoringOtherApps(true);
            self.window.makeFirstResponder(Some(&self.view));
            let target = &self.timer_target;
            let timer = unsafe {
                NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
                    POPUP_INTERVAL,
                    target,
                    sel!(popupTick:),
                    None,
                    true,
                )
            };
            self.popup_timer = Some(timer);
            self.shown = true;
        }
        true
    }

    fn hide_card(&mut self) {
        if !self.shown || self.hiding {
            return;
        }
        self.hiding = true;
        HIDING.store(true, Ordering::SeqCst);
        if let Some(timer) = self.popup_timer.take() {
            timer.invalidate();
        }
        self.window.orderOut(None);
        HIDING.store(false, Ordering::SeqCst);
        self.shown = false;
        self.hover = None;
        self.model.hover = None;
        self.hidden_at_ms = now_ms();
        self.hiding = false;
    }

    fn toggle_card(&mut self) {
        if self.shown {
            self.hide_card();
            return;
        }
        if now_ms() - self.hidden_at_ms < 300 {
            return;
        }
        self.hover = None;
        self.model.hover = None;
        self.refresh_card(false);
    }

    fn action_at(&self, x: f64, y: f64) -> Option<Action> {
        self.plan
            .hits
            .iter()
            .rev()
            .find_map(|(action, area)| area.contains(x, y).then_some(*action))
    }

    fn command(&mut self, action: Action) {
        match action {
            Action::ZoneLocal | Action::ZoneUtc => {
                self.zone = if action == Action::ZoneLocal {
                    Zone::Local
                } else {
                    Zone::Utc
                };
                write_integer("Zone", if self.zone == Zone::Utc { 1 } else { 0 });
                self.refresh_card(true);
            }
            Action::ToggleNotify => {
                self.notify = !self.notify;
                write_bool("Notify", self.notify);
                self.refresh_card(true);
            }
            Action::ToggleAutostart => {
                let enabled = !self.autostart;
                if set_autostart(&self.exe, enabled) {
                    self.autostart = enabled;
                }
                self.refresh_card(true);
            }
            Action::Clock24 | Action::Clock12 => {
                self.twelve_hour = action == Action::Clock12;
                write_bool("Clock12", self.twelve_hour);
                self.refresh_card(true);
            }
            Action::OpenPricing => {
                self.hide_card();
                open_url(PRICING_URL);
            }
            Action::OpenGithub => {
                self.hide_card();
                open_url(GITHUB_URL);
            }
            Action::CheckUpdates => {
                if self.update_busy {
                    self.update_manual = true;
                    if self.update_line == idle_update_line() {
                        self.update_line = status_update_line("Checking…");
                    }
                } else {
                    self.start_update_check(true);
                }
                if self.shown {
                    self.refresh_card(true);
                }
            }
            Action::Quit => self.exit(),
        }
    }

    fn start_update_check(&mut self, manual: bool) {
        if self.update_busy {
            if manual {
                self.update_manual = true;
            }
            return;
        }
        self.update_busy = true;
        self.update_manual = manual;
        if manual {
            self.update_line = status_update_line("Checking…");
        }
        std::thread::spawn(move || {
            let result = perform_update_check();
            if let Ok(mut slot) = UPDATE_RESULT.lock() {
                *slot = Some(result);
            }
        });
        if let Some(timer) = self.update_poll_timer.take() {
            timer.invalidate();
        }
        let target = &self.timer_target;
        let timer = unsafe {
            NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
                0.25,
                target,
                sel!(updatePoll:),
                None,
                true,
            )
        };
        self.update_poll_timer = Some(timer);
    }

    fn poll_update(&mut self) {
        let Some(result) = UPDATE_RESULT.lock().ok().and_then(|mut slot| slot.take()) else {
            return;
        };
        if let Some(timer) = self.update_poll_timer.take() {
            timer.invalidate();
        }
        self.update_busy = false;
        let manual = self.update_manual;
        self.update_manual = false;
        let now = now_secs();
        self.last_update_check = now;
        let defaults = NSUserDefaults::standardUserDefaults();
        defaults.setInteger_forKey(now as isize, &NSString::from_str("LastUpdateCheck"));
        match result {
            UpdateResult::UpToDate => {
                self.update_line = if manual {
                    status_update_line("Up to date")
                } else {
                    idle_update_line()
                };
            }
            UpdateResult::Failed => {
                self.update_line = if manual {
                    status_update_line("Check failed")
                } else {
                    idle_update_line()
                };
            }
            UpdateResult::Updated { version, staged } => {
                self.update_line = progress_update_line(&version);
                if self.shown {
                    self.refresh_card(true);
                }
                if apply_update(&staged, &self.exe) {
                    self.exit();
                    return;
                }
                self.update_line = status_update_line("Check failed");
            }
        }
        if self.shown {
            self.refresh_card(true);
        }
    }

    fn exit(&mut self) {
        self.hide_card();
        if let Some(timer) = self.tray_timer.take() {
            timer.invalidate();
        }
        if let Some(timer) = self.update_poll_timer.take() {
            timer.invalidate();
        }
        self.tray = None;
        let ns_app = NSApplication::sharedApplication(self.mtm);
        ns_app.terminate(None);
    }
}

pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    #[cfg(not(feature = "bench"))]
    if args.iter().any(|arg| arg == "--bench") {
        eprintln!("this build has no --bench; rebuild with --features bench");
        return;
    }
    #[cfg(feature = "bench")]
    if let Some(index) = args.iter().position(|arg| arg == "--bench") {
        let iterations = args
            .get(index + 1)
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(2000);
        bench(iterations);
        return;
    }
    if args.iter().any(|arg| arg == "--version") {
        println!("DeepSeek Price Clock {} (macOS)", env!("CARGO_PKG_VERSION"));
        return;
    }

    let Some(mtm) = MainThreadMarker::new() else {
        eprintln!("this app must start on the main thread");
        return;
    };
    let ns_app = NSApplication::sharedApplication(mtm);
    let delegate = Delegate::new(mtm);
    ns_app.setDelegate(Some(objc2::runtime::ProtocolObject::from_ref(&*delegate)));
    ns_app.run();
}

struct DelegateIvars {
    _private: (),
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DeepSeekClockAppDelegate"]
    #[ivars = DelegateIvars]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSApplicationDelegate for Delegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_finish_launching(&self, _notification: &NSNotification) {
            let mtm = MainThreadMarker::from(self);
            let ns_app = NSApplication::sharedApplication(mtm);
            ns_app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
            if let Some(app) = App::new(mtm) {
                unsafe {
                    *APP.0.get() = Some(app);
                }
            } else {
                ns_app.terminate(None);
            }
        }

        #[unsafe(method(applicationWillTerminate:))]
        fn will_terminate(&self, _notification: &NSNotification) {
            with_app(|app| {
                if let Some(timer) = app.popup_timer.take() {
                    timer.invalidate();
                }
                if let Some(timer) = app.tray_timer.take() {
                    timer.invalidate();
                }
                if let Some(timer) = app.update_poll_timer.take() {
                    timer.invalidate();
                }
                app.tray = None;
            });
        }
    }
);

impl Delegate {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(DelegateIvars { _private: () });
        unsafe { msg_send![super(this), init] }
    }
}

// --------------------------------------------------------------------------
// Global entry points used by the view and tray callback

fn on_tray_event(event: TrayIconEvent) {
    if let TrayIconEvent::Click {
        button,
        button_state,
        ..
    } = event
    {
        if button_state == MouseButtonState::Up
            && matches!(button, MouseButton::Left | MouseButton::Right)
        {
            with_app(|app| app.toggle_card());
        }
    }
}

pub fn card_mouse_down(x: f64, y: f64) {
    with_app(|app| {
        if let Some(action) = app.action_at(x, y) {
            app.command(action);
        }
    });
}

pub fn card_mouse_moved(x: f64, y: f64) {
    with_app(|app| {
        let hover = app.action_at(x, y);
        if hover != app.hover {
            app.hover = hover;
            app.model.hover = hover;
            app.view.setNeedsDisplay(true);
        }
    });
}

pub fn card_mouse_exit() {
    with_app(|app| {
        if app.hover.is_some() {
            app.hover = None;
            app.model.hover = None;
            app.view.setNeedsDisplay(true);
        }
    });
}

pub fn card_escape() {
    with_app(|app| app.hide_card());
}

// --------------------------------------------------------------------------
// Placement

fn place_card(app: &App, mtm: MainThreadMarker) -> (f64, f64) {
    let (card_w, card_h) = (app.plan.card_w, app.plan.card_h);
    let anchor = status_item_rect(app, mtm);
    let mut visible = NSScreen::mainScreen(mtm)
        .map(|s| s.visibleFrame())
        .unwrap_or(NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(1440.0, 900.0),
        ));
    if let Some(a) = anchor {
        for screen in NSScreen::screens(mtm).iter() {
            let frame = screen.frame();
            if a.origin.x >= frame.origin.x && a.origin.x <= frame.origin.x + frame.size.width {
                visible = screen.visibleFrame();
                break;
            }
        }
    }
    let gap = 6.0;
    let mut x = match anchor {
        Some(a) => a.origin.x + a.size.width - card_w,
        None => visible.origin.x + visible.size.width - card_w - 8.0,
    };
    let mut y = match anchor {
        Some(a) => a.origin.y - gap - card_h,
        None => visible.origin.y + visible.size.height - card_h - 8.0,
    };
    let min_x = visible.origin.x + 8.0;
    let max_x = (visible.origin.x + visible.size.width - card_w - 8.0).max(min_x);
    x = x.clamp(min_x, max_x);
    let min_y = visible.origin.y + 8.0;
    let max_y = (visible.origin.y + visible.size.height - card_h - 8.0).max(min_y);
    y = y.clamp(min_y, max_y);
    (x, y)
}

fn status_item_rect(app: &App, mtm: MainThreadMarker) -> Option<NSRect> {
    let tray = app.tray.as_ref()?;
    let item = tray.ns_status_item()?;
    let button = item.button(mtm)?;
    let window = button.window()?;
    let rect_in_window = button.convertRect_toView(button.bounds(), None);
    Some(window.convertRectToScreen(rect_in_window))
}

// --------------------------------------------------------------------------
// Settings, time, appearance

fn write_bool(key: &str, value: bool) {
    let defaults = NSUserDefaults::standardUserDefaults();
    defaults.setBool_forKey(value, &NSString::from_str(key));
}

fn write_integer(key: &str, value: i64) {
    let defaults = NSUserDefaults::standardUserDefaults();
    defaults.setInteger_forKey(value as _, &NSString::from_str(key));
}

fn local_offset_minutes(now: i64) -> i64 {
    let tz = NSTimeZone::localTimeZone();
    let date = NSDate::dateWithTimeIntervalSince1970(now as f64);
    tz.secondsFromGMTForDate(&date) as i64 / 60
}

fn system_is_dark(mtm: MainThreadMarker) -> bool {
    let app = NSApplication::sharedApplication(mtm);
    let appearance = app.effectiveAppearance();
    appearance
        .name()
        .isEqualToString(unsafe { NSAppearanceNameDarkAqua })
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn state_rgb(peak: bool, dark: bool) -> (u8, u8, u8) {
    match (peak, dark) {
        (true, true) => (0xFF, 0x7B, 0x72),
        (true, false) => (0xCF, 0x22, 0x2E),
        (false, true) => (0x57, 0xE3, 0x89),
        (false, false) => (0x1A, 0x7F, 0x37),
    }
}

fn tray_icon_for(peak: bool, dark: bool) -> Option<Icon> {
    let rgb = state_rgb(peak, dark);
    let mut rgba = Vec::with_capacity(TRAY_SIZE * TRAY_SIZE * 4);
    for &a in TRAY_MASK {
        rgba.push(rgb.0);
        rgba.push(rgb.1);
        rgba.push(rgb.2);
        rgba.push(a);
    }
    Icon::from_rgba(rgba, TRAY_SIZE as u32, TRAY_SIZE as u32).ok()
}

fn open_url(url: &str) {
    if let Some(ns_url) = NSURL::URLWithString(&NSString::from_str(url)) {
        NSWorkspace::sharedWorkspace().openURL(&ns_url);
    }
}

#[allow(deprecated)]
fn notify_switch(kind: Kind) {
    let model = &MODELS[0];
    let (title, rates) = if kind.is_peak() {
        ("DeepSeek: peak pricing started", &model.peak)
    } else {
        ("DeepSeek: off-peak started (half price)", &model.off)
    };
    let body = format!(
        "{} is now {} in, {} out per 1M tokens.",
        model.name, rates[0], rates[2]
    );
    let notification = NSUserNotification::new();
    notification.setTitle(Some(&NSString::from_str(title)));
    notification.setInformativeText(Some(&NSString::from_str(&body)));
    notification.setSoundName(Some(unsafe { NSUserNotificationDefaultSoundName }));
    NSUserNotificationCenter::defaultUserNotificationCenter().deliverNotification(&notification);
}

// --------------------------------------------------------------------------
// Launch at login (a per-user LaunchAgent)

fn current_exe() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.canonicalize().ok().or(Some(p)))
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "deepseek-price-clock".to_string())
}

fn autostart_plist_path() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"));
    home.join("Library")
        .join("LaunchAgents")
        .join(format!("{LABEL}.plist"))
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn plist_contents(exe: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
         \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n\
         \t<key>Label</key>\n\
         \t<string>{LABEL}</string>\n\
         \t<key>ProgramArguments</key>\n\
         \t<array>\n\
         \t\t<string>{}</string>\n\
         \t</array>\n\
         \t<key>RunAtLoad</key>\n\
         \t<true/>\n\
         \t<key>ProcessType</key>\n\
         \t<string>Interactive</string>\n\
         </dict>\n\
         </plist>\n",
        xml_escape(exe)
    )
}

fn autostart_enabled() -> bool {
    autostart_plist_path().is_file()
}

fn launchctl(args: &[&str]) -> bool {
    Command::new("/bin/launchctl")
        .args(args)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn uid_string() -> String {
    format!("gui/{}", unsafe { libc::getuid() })
}

fn set_autostart(exe: &str, enabled: bool) -> bool {
    let path = autostart_plist_path();
    let Some(parent) = path.parent() else {
        return false;
    };
    let path_str = path.to_string_lossy().into_owned();
    let uid = uid_string();
    if enabled {
        if fs::create_dir_all(parent).is_err() {
            return false;
        }
        if fs::write(&path, plist_contents(exe)).is_err() {
            return false;
        }
        // Best effort: the plist already makes login start it; bootstrap also
        // starts it now without waiting for the next login.
        if !launchctl(&["bootstrap", &uid, &path_str]) {
            let _ = launchctl(&["load", "-w", &path_str]);
        }
        true
    } else {
        let _ = launchctl(&["bootout", &uid, &path_str]);
        let _ = launchctl(&["unload", "-w", &path_str]);
        let _ = fs::remove_file(&path);
        true
    }
}

fn adopt_autostart(exe: &str) {
    let path = autostart_plist_path();
    if let Ok(existing) = fs::read_to_string(&path) {
        let wanted = plist_contents(exe);
        if existing != wanted {
            let _ = fs::write(&path, wanted);
            let path_str = path.to_string_lossy().into_owned();
            let uid = uid_string();
            let _ = launchctl(&["bootout", &uid, &path_str]);
            let _ = launchctl(&["bootstrap", &uid, &path_str]);
        }
    }
}

// --------------------------------------------------------------------------
// Self-update

fn idle_update_line() -> String {
    format!("v{VERSION} ↻")
}

fn status_update_line(status: &str) -> String {
    format!("v{VERSION} · {status}")
}

fn progress_update_line(next: &str) -> String {
    format!("v{VERSION} → v{next}…")
}

fn perform_update_check() -> UpdateResult {
    let Some(json) = curl_get(update::RELEASE_API_URL, 1_000_000, "20") else {
        return UpdateResult::Failed;
    };
    let json = String::from_utf8_lossy(&json);
    let Some(tag) = update::release_tag(&json) else {
        return UpdateResult::Failed;
    };
    if !update::is_newer(&tag, VERSION) {
        return UpdateResult::UpToDate;
    }
    let version = tag.trim_start_matches(['v', 'V']).to_string();
    let work = std::env::temp_dir().join(format!(
        "dsc-update-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    ));
    let _ = fs::remove_dir_all(&work);
    if fs::create_dir_all(&work).is_err() {
        return UpdateResult::Failed;
    }
    let zip = work.join("app.zip");
    let url = update::asset_url(&tag, update::ASSET);
    let mut cmd = Command::new("/usr/bin/curl");
    cmd.args([
        "-fsSL",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--max-time",
        "120",
        "--max-filesize",
        "52428800",
        "-H",
    ])
    .arg(format!("User-Agent: DeepSeekPriceClock/{VERSION}"))
    .arg("-o")
    .arg(&zip)
    .arg(&url);
    let ok = cmd
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    let size = fs::metadata(&zip).map(|m| m.len()).unwrap_or(0);
    let magic_ok = fs::read(&zip)
        .map(|bytes| bytes.len() >= 1024 && bytes.starts_with(b"PK"))
        .unwrap_or(false);
    if !ok || size < 1024 || !magic_ok {
        let _ = fs::remove_dir_all(&work);
        return UpdateResult::Failed;
    }
    // Unpack and sanity-check the app before the running copy exits; a
    // truncated or invalid download must never leave the user without a clock.
    let extract = work.join("extract");
    let unpacked = Command::new("/usr/bin/ditto")
        .args(["-x", "-k"])
        .arg(&zip)
        .arg(&extract)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    let app = extract.join("DeepSeekPriceClock.app");
    let binary = app
        .join("Contents")
        .join("MacOS")
        .join("DeepSeekPriceClock");
    if !unpacked || !binary.is_file() {
        let _ = fs::remove_dir_all(&work);
        return UpdateResult::Failed;
    }
    let _ = fs::remove_file(&zip);
    let staged_app = work.join("DeepSeekPriceClock.app");
    if fs::rename(&app, &staged_app).is_err() {
        let _ = fs::remove_dir_all(&work);
        return UpdateResult::Failed;
    }
    let _ = fs::remove_dir_all(&extract);
    UpdateResult::Updated {
        version,
        staged: work,
    }
}

fn curl_get(url: &str, max_bytes: usize, timeout_secs: &str) -> Option<Vec<u8>> {
    let out = Command::new("/usr/bin/curl")
        .args([
            "-fsSL",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--max-time",
            timeout_secs,
            "--max-filesize",
        ])
        .arg(max_bytes.to_string())
        .arg("-H")
        .arg(format!("User-Agent: DeepSeekPriceClock/{VERSION}"))
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() || out.stdout.len() > max_bytes {
        return None;
    }
    Some(out.stdout)
}

/// The running `.app` bundle containing `exe`, if the binary is inside one.
fn app_bundle_for(exe: &str) -> Option<PathBuf> {
    for ancestor in Path::new(exe).ancestors() {
        if ancestor.extension().and_then(|e| e.to_str()) == Some("app") {
            return Some(ancestor.to_path_buf());
        }
    }
    None
}

fn sh_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// Wait for this process to exit, unpack the downloaded universal app over
/// the current bundle (or `~/Applications` when the current location is not
/// writable), clear quarantine and launch the new build.
fn apply_update(staged: &Path, exe: &str) -> bool {
    let pid = std::process::id();
    let target = app_bundle_for(exe)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let target = if target.is_empty() {
        "''".to_string()
    } else {
        sh_quote(&target)
    };
    let new = sh_quote(&staged.join("DeepSeekPriceClock.app").to_string_lossy());
    let work = sh_quote(&staged.to_string_lossy());
    let script = format!(
        r#"(
i=0
while kill -0 {pid} 2>/dev/null; do
  sleep 0.2
  i=$((i + 1))
  if [ "$i" -ge 150 ]; then exit 1; fi
done
NEW={new}
TARGET={target}
if [ -d "$NEW" ] && [ -n "$TARGET" ] && [ -w "$(dirname "$TARGET")" ]; then
  rm -rf "$TARGET.old" "$TARGET.new"
  if mv "$NEW" "$TARGET.new" 2>/dev/null; then
    mv "$TARGET" "$TARGET.old" 2>/dev/null
    if mv "$TARGET.new" "$TARGET" 2>/dev/null; then
      rm -rf "$TARGET.old"
      xattr -dr com.apple.quarantine "$TARGET" 2>/dev/null
      open "$TARGET"
      rm -rf {work}
      exit 0
    fi
    mv "$TARGET.old" "$TARGET" 2>/dev/null
    rm -rf "$TARGET.new"
  fi
fi
if [ -d "$NEW" ]; then
  DEST="$HOME/Applications/DeepSeekPriceClock.app"
  mkdir -p "$HOME/Applications"
  rm -rf "$DEST"
  if mv "$NEW" "$DEST" 2>/dev/null; then
    xattr -dr com.apple.quarantine "$DEST" 2>/dev/null
    open "$DEST"
    rm -rf {work}
    exit 0
  fi
fi
if [ -n "$TARGET" ] && [ -d "$TARGET.old" ] && [ ! -d "$TARGET" ]; then
  mv "$TARGET.old" "$TARGET" 2>/dev/null
fi
if [ -n "$TARGET" ] && [ -d "$TARGET" ]; then open "$TARGET"; fi
rm -rf {work}
)"#,
        pid = pid,
        new = new,
        target = target,
        work = work,
    );
    Command::new("/bin/sh")
        .arg("-c")
        .arg(script)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .is_ok()
}

// --------------------------------------------------------------------------
// Benchmark for the per-tick path (feature-gated)

#[cfg(feature = "bench")]
fn bench(iterations: usize) {
    let Some(mtm) = MainThreadMarker::new() else {
        eprintln!("--bench must run on the main thread");
        return;
    };
    let _ = NSApplication::sharedApplication(mtm);
    let fonts = Fonts::new();
    let now = now_secs();
    for _ in 0..16 {
        let model = build_model(now, 0, Zone::Local, true, None, true, false, false);
        std::hint::black_box(layout(&model, &fonts));
    }
    let mut samples = Vec::with_capacity(iterations);
    for i in 0..iterations {
        let started = std::time::Instant::now();
        let model = build_model(
            now + i as i64,
            0,
            Zone::Local,
            true,
            None,
            true,
            false,
            false,
        );
        std::hint::black_box(layout(&model, &fonts));
        samples.push(started.elapsed().as_nanos() as u64);
    }
    samples.sort_unstable();
    let at = |p: usize| samples[(samples.len() - 1) * p / 100];
    let mean = samples.iter().sum::<u64>() / samples.len() as u64;
    println!("iterations {iterations}");
    println!(
        "mean {mean} ns   p50 {}   p95 {}   p99 {}   max {}",
        at(50),
        at(95),
        at(99),
        samples[samples.len() - 1]
    );
}
