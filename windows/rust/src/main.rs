//! Windows 11 tray clock for DeepSeek peak/off-peak pricing.
//!
//! The tray dot opens a card that mirrors the GNOME Shell extension's menu:
//! status dot, live countdown, the 24-hour timeline, the next price windows and
//! the current rates, in the Windows light or dark app theme. The card is
//! drawn by [`paint`], not assembled from Win32 menu items, which is what makes
//! the two builds look like the same app.
//!
//! It is still small: one hidden window, one tray icon, and a card that only
//! exists while it is open. The pricing rules live in
//! [`deepseek_price_clock::pricing`] and are shared with the GNOME extension.
//!
//! Build it from any platform:
//!
//! ```text
//! cargo build --release --target x86_64-pc-windows-gnu
//! ```

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(not(windows))]
fn main() {
    eprintln!(
        "The tray clock only runs on Windows. Its pricing rules are pure Rust, so \
         `cargo test --lib` works here."
    );
}

#[cfg(windows)]
fn main() {
    win::run();
}

#[cfg(windows)]
mod paint;

#[cfg(windows)]
mod win {
    use std::cell::UnsafeCell;
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Mutex;
    #[cfg(feature = "bench")]
    use std::time::Instant;
    use std::time::{SystemTime, UNIX_EPOCH};

    use deepseek_price_clock::pricing::{self, Kind};
    use deepseek_price_clock::update;

    use crate::paint::{self, Action, Card, Model, RateRow, Surface, WindowRow, Zone};

    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, HWND, LPARAM, LRESULT,
        POINT, RECT, SYSTEMTIME, WPARAM,
    };
    use windows_sys::Win32::Graphics::Gdi::{
        CreateBitmap, CreateDIBSection, DeleteObject, GetDC, GetMonitorInfoW, MonitorFromPoint,
        ReleaseDC, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC, MONITORINFO,
        MONITOR_DEFAULTTONEAREST, RGBQUAD,
    };
    use windows_sys::Win32::Networking::WinHttp::{
        WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
        WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
        WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts, INTERNET_DEFAULT_HTTPS_PORT,
        WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_OPTION_REDIRECT_POLICY,
        WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS, WINHTTP_QUERY_CONTENT_LENGTH,
        WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
    };
    use windows_sys::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW};
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegGetValueW, RegOpenKeyExW, RegSetValueExW,
        HKEY_CURRENT_USER, KEY_SET_VALUE, REG_DWORD, REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
    };
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::System::Time::SystemTimeToTzSpecificLocalTime;
    use windows_sys::Win32::UI::HiDpi::{
        GetDpiForMonitor, GetDpiForSystem, SetProcessDpiAwarenessContext,
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, MDT_EFFECTIVE_DPI,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TRACKMOUSEEVENT};
    use windows_sys::Win32::UI::Shell::{
        ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO,
        NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateIconFromResourceEx, CreateIconIndirect, CreateWindowExW, DefWindowProcW, DestroyIcon,
        DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, GetSystemMetrics, KillTimer,
        LoadCursorW, LookupIconIdFromDirectoryEx, PostMessageW, PostQuitMessage, RegisterClassW,
        RegisterWindowMessageW, SetCursor, SetForegroundWindow, SetTimer, ShowWindow,
        TranslateMessage, UpdateLayeredWindow, HICON, ICONINFO, IDC_ARROW, IDC_HAND,
        LR_DEFAULTCOLOR, MSG, SM_CXSMICON, SW_SHOWNA, WM_ACTIVATE, WM_APP, WM_CONTEXTMENU,
        WM_DESTROY, WM_ENDSESSION, WM_KEYDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONUP,
        WM_SETTINGCHANGE, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
        WS_POPUP,
    };

    const APP_NAME: &str = "DeepSeek Price Clock";
    const WINDOW_CLASS: &str = "DeepSeekPriceClockWindow";
    const MUTEX_NAME: &str = "Local\\DeepSeekPriceClock";
    const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    const RUN_VALUE: &str = "DeepSeekPriceClock";
    const SETTINGS_KEY: &str = "Software\\DeepSeekPriceClock";
    const THEME_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";
    const PRICING_URL: &str = "https://api-docs.deepseek.com/quick_start/pricing";
    const GITHUB_URL: &str = "https://github.com/E4crypt3d";
    const TASKBAR_CREATED_MESSAGE: &str = "TaskbarCreated";

    const TRAY_ICON_ID: u32 = 1;
    const TRAY_MESSAGE: u32 = WM_APP + 1;
    const UPDATE_MESSAGE: u32 = WM_APP + 2;
    const TIMER_REFRESH: usize = 1;
    const TIMER_POPUP: usize = 2;
    const VERSION: &str = env!("CARGO_PKG_VERSION");
    /// The tooltip and the dot only need a minute's worth of accuracy; the card
    /// has its own one second timer while it is open.
    const REFRESH_MS: u32 = 20_000;
    const POPUP_MS: u32 = 1_000;

    /// `WM_MOUSELEAVE`, which windows-sys only exports from the controls module.
    const WM_MOUSELEAVE: u32 = 0x02A3;
    /// `WM_THEMECHANGED`.
    const WM_THEMECHANGED: u32 = 0x031A;
    const VK_ESCAPE: usize = 0x1B;

    /// Rates per 1M tokens (input cache hit, input cache miss, output), from the
    /// upstream extension's table and `price.js`.
    const MODELS: &[ModelRate] = &[
        ModelRate {
            name: "V4.1 Flash",
            off: ["$0.15", "$0.003", "$0.60"],
            peak: ["$0.30", "$0.006", "$1.20"],
        },
        ModelRate {
            name: "V4 Pro",
            off: ["$0.66", "$0.022", "$1.98"],
            peak: ["$1.32", "$0.044", "$3.96"],
        },
    ];

    struct ModelRate {
        name: &'static str,
        off: [&'static str; 3],
        peak: [&'static str; 3],
    }

    /// `TaskbarCreated`, registered once before the icon is added. Explorer
    /// broadcasts it when it restarts, which is how the indicator comes back
    /// after a crash instead of silently vanishing.
    static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

    /// The app lives for the whole message loop, so the window procedure needs a
    /// stable place to find it. Windows and the card run on this one thread.
    struct AppCell(UnsafeCell<Option<App>>);
    // SAFETY: only touched from the thread that created the window.
    unsafe impl Sync for AppCell {}

    static APP: AppCell = AppCell(UnsafeCell::new(None));

    enum UpdateResult {
        UpToDate,
        Updated { version: String, staged: PathBuf },
        Failed,
    }

    static UPDATE_RESULT: Mutex<Option<UpdateResult>> = Mutex::new(None);

    /// Run `f` against the app if it has been created. The closure must not pump
    /// messages, so no second `&mut App` can exist while it runs.
    unsafe fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
        (*APP.0.get()).as_mut().map(f)
    }

    struct App {
        hwnd: HWND,
        nid: NOTIFYICONDATAW,
        /// The DeepSeek whale, tinted green off-peak and red peak, and rebuilt
        /// only when the state, theme or DPI actually changes.
        icon: TrayIcon,
        last_kind: Option<Kind>,
        notify: bool,
        zone: Zone,
        dark: bool,
        /// 12-hour times, remembered between sessions like the zone.
        twelve_hour: bool,
        /// Cached autostart state. Reading it is a registry round trip, and it
        /// used to run on every one-second repaint for a value that changes
        /// only when the switch is clicked or the user edits the Run key.
        autostart: bool,
        /// DPI scale of the monitor the card opened on. Queried once per open
        /// instead of once per repaint: the card never moves while it is up.
        scale: f32,
        icon_added: bool,
        shown: bool,
        hover: Option<Action>,
        hits: Vec<(Action, RECT)>,
        /// Reused across every repaint, so an open card allocates nothing per
        /// second and a closed one allocates nothing at all.
        surface: Surface,
        /// Screen position of the card's visible top-left, kept while it is
        /// open so a repaint never makes it jump under the mouse.
        origin: (i32, i32),
        hidden_at_ms: i64,
        exe: String,
        /// Tiny header line showing the version and update status.
        update_line: String,
        update_busy: bool,
        /// True when the user asked for this check (or clicked while the
        /// background check was already running), so the result is shown.
        update_manual: bool,
        last_update_check: i64,
    }

    impl App {
        fn new(hwnd: HWND) -> App {
            let mut nid: NOTIFYICONDATAW = unsafe { zeroed() };
            nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = hwnd;
            nid.uID = TRAY_ICON_ID;
            nid.uCallbackMessage = TRAY_MESSAGE;
            let exe = current_exe();
            // A newer copy started from a different folder takes the entry over,
            // so the next login starts this build rather than the old one.
            adopt_autostart(&exe);
            App {
                hwnd,
                nid,
                icon: TrayIcon::new(),
                last_kind: None,
                notify: read_dword("Notify").map(|v| v != 0).unwrap_or(true),
                zone: match read_dword("Zone") {
                    Some(1) => Zone::Utc,
                    _ => Zone::Local,
                },
                dark: system_is_dark(),
                twelve_hour: read_dword("Clock12").map(|v| v != 0).unwrap_or(false),
                autostart: autostart_enabled(),
                scale: 1.0,
                icon_added: false,
                shown: false,
                hover: None,
                hits: Vec::new(),
                surface: Surface::default(),
                origin: (0, 0),
                hidden_at_ms: 0,
                exe,
                update_line: idle_update_line(),
                update_busy: false,
                update_manual: false,
                last_update_check: read_dword("LastUpdateCheck").map(|v| v as i64).unwrap_or(0),
            }
        }

        /// Paint the tray icon and tooltip. Called every 20 s and after a theme
        /// switch, so a lost icon is put back within one tick.
        fn refresh_tray(&mut self) {
            let now = now_secs();
            let kind = pricing::kind_at(now);
            let next = pricing::next_switch(now);
            // Re-read here rather than per repaint: this runs every 20 s, so an
            // external change to the Run key still shows up promptly.
            self.autostart = autostart_enabled();
            if !self.update_busy
                && update::check_due(now, self.last_update_check, update::CHECK_INTERVAL_SECS)
            {
                self.start_update_check(false);
            }
            let left = pricing::format_countdown(next.time - now);

            // One-shot adaptive timer: wake at most every REFRESH_MS, and wake
            // 50 ms after a price flip instead of up to 20 s late.
            let delay = pricing::refresh_delay_ms(now_ms(), next.time, REFRESH_MS as i64) as u32;
            unsafe {
                SetTimer(self.hwnd, TIMER_REFRESH, delay, None);
            }

            let icon = self.icon.get(kind.is_peak(), self.dark);
            self.nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
            self.nid.hIcon = icon;
            self.nid.szTip = fixed_text(&format!(
                "DeepSeek {} · {left} left",
                kind.label().to_lowercase()
            ));

            if self.icon_added {
                self.icon_added = unsafe { Shell_NotifyIconW(NIM_MODIFY, &self.nid) != 0 };
            }
            if !self.icon_added {
                self.icon_added = unsafe { Shell_NotifyIconW(NIM_ADD, &self.nid) != 0 };
            }

            if let Some(last) = self.last_kind {
                if last != kind && self.notify {
                    self.notify_switch(kind);
                }
            }
            self.last_kind = Some(kind);
        }

        fn notify_switch(&mut self, kind: Kind) {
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

            self.nid.uFlags = NIF_INFO;
            self.nid.szInfo = fixed_text(&body);
            self.nid.szInfoTitle = fixed_text(title);
            self.nid.dwInfoFlags = NIIF_INFO;
            unsafe {
                Shell_NotifyIconW(NIM_MODIFY, &self.nid);
            }
        }

        /// Render and show the card. `keep_origin` is used for the one second
        /// tick and hover repaints so the panel does not follow the pointer.
        fn show_popup(&mut self, keep_origin: bool) -> bool {
            let mut model = build_model(
                now_secs(),
                self.zone,
                self.dark,
                self.hover,
                self.notify,
                self.autostart,
                self.twelve_hour,
            );
            model.update_line = self.update_line.clone();
            // The scale is fixed for the life of an open card: `place_card`
            // only runs on a fresh open, so re-querying the monitor every
            // second would be two syscalls for an unchanging value.
            if !keep_origin || !self.shown {
                self.scale = dpi_scale_at_cursor();
            }
            let scale = self.scale;
            // One surface for the life of the app: the card repaints every
            // second, so it must not allocate a DIB or a font family per frame.
            let Some(card) = paint::paint(&mut self.surface, &model, scale) else {
                return false;
            };

            if !keep_origin || !self.shown {
                let (x, y) = place_card(&card);
                self.origin = (x, y);
            }

            let (x, y) = self.origin;
            unsafe {
                let screen: HDC = GetDC(null_mut());
                if screen.is_null() {
                    return false;
                }
                let destination = POINT {
                    x: x - card.offset_x,
                    y: y - card.offset_y,
                };
                let size = windows_sys::Win32::Foundation::SIZE {
                    cx: card.width,
                    cy: card.height,
                };
                let source = POINT { x: 0, y: 0 };
                let blend = windows_sys::Win32::Graphics::Gdi::BLENDFUNCTION {
                    BlendOp: windows_sys::Win32::Graphics::Gdi::AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: windows_sys::Win32::Graphics::Gdi::AC_SRC_ALPHA as u8,
                };
                UpdateLayeredWindow(
                    self.hwnd,
                    screen,
                    &destination,
                    &size,
                    card.hdc,
                    &source,
                    0,
                    &blend,
                    windows_sys::Win32::UI::WindowsAndMessaging::ULW_ALPHA,
                );
                ReleaseDC(null_mut(), screen);
            }

            // Reuse the click-area vector's allocation on every repaint.
            self.hits.clear();
            self.hits.extend_from_slice(&card.hits);

            if !self.shown {
                unsafe {
                    ShowWindow(self.hwnd, SW_SHOWNA);
                    SetForegroundWindow(self.hwnd);
                    SetTimer(self.hwnd, TIMER_POPUP, POPUP_MS, None);
                }
                self.shown = true;
            }
            true
        }

        fn hide_popup(&mut self) {
            if !self.shown {
                return;
            }
            unsafe {
                KillTimer(self.hwnd, TIMER_POPUP);
                ShowWindow(
                    self.hwnd,
                    windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE,
                );
            }
            self.shown = false;
            self.hover = None;
            self.hits.clear();
            self.hidden_at_ms = now_ms();
        }

        fn toggle_popup(&mut self) {
            // Clicking the tray icon while the card is open first deactivates
            // the card (which hides it) and then arrives here; without this
            // guard the same click would immediately reopen it.
            if !self.shown && now_ms() - self.hidden_at_ms < 300 {
                return;
            }
            if self.shown {
                self.hide_popup();
            } else {
                self.show_popup(false);
            }
        }

        fn action_at(&self, x: i32, y: i32) -> Option<Action> {
            self.hits.iter().rev().find_map(|(action, area)| {
                (x >= area.left && x < area.right && y >= area.top && y < area.bottom)
                    .then_some(*action)
            })
        }

        fn command(&mut self, action: Action) {
            match action {
                Action::ZoneLocal | Action::ZoneUtc => {
                    self.zone = if action == Action::ZoneLocal {
                        Zone::Local
                    } else {
                        Zone::Utc
                    };
                    write_dword("Zone", if self.zone == Zone::Utc { 1 } else { 0 });
                    self.show_popup(true);
                }
                Action::ToggleNotify => {
                    self.notify = !self.notify;
                    write_dword("Notify", self.notify as u32);
                    self.show_popup(true);
                }
                Action::ToggleAutostart => {
                    let enabled = !self.autostart;
                    if set_autostart(&self.exe, enabled) {
                        self.autostart = enabled;
                    }
                    self.show_popup(true);
                }
                Action::Clock24 | Action::Clock12 => {
                    self.twelve_hour = action == Action::Clock12;
                    write_dword("Clock12", self.twelve_hour as u32);
                    self.show_popup(true);
                }
                Action::OpenPricing => {
                    self.hide_popup();
                    open_pricing_page();
                }
                Action::OpenGithub => {
                    self.hide_popup();
                    open_github_page();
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
                        self.show_popup(true);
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
            spawn_update_check(self.hwnd as usize);
        }

        fn handle_update_result(&mut self) {
            let Some(result) = UPDATE_RESULT.lock().ok().and_then(|mut slot| slot.take()) else {
                return;
            };
            self.update_busy = false;
            let manual = self.update_manual;
            self.update_manual = false;
            let now = now_secs();
            self.last_update_check = now;
            write_dword("LastUpdateCheck", now.clamp(0, u32::MAX as i64) as u32);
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
                        self.show_popup(true);
                    }
                    if apply_update(&staged, &self.exe) {
                        self.exit();
                        return;
                    }
                    self.update_line = status_update_line("Check failed");
                }
            }
            if self.shown {
                self.show_popup(true);
            }
        }

        /// Remove the dot before leaving so the shell does not keep a ghost,
        /// then end the message loop.
        fn exit(&mut self) {
            unsafe {
                Shell_NotifyIconW(NIM_DELETE, &self.nid);
                self.icon_added = false;
                KillTimer(self.hwnd, TIMER_REFRESH);
                KillTimer(self.hwnd, TIMER_POPUP);
                DestroyWindow(self.hwnd);
            }
        }
    }

    // ----------------------------------------------------------------------
    // Card content

    fn build_model(
        now: i64,
        zone: Zone,
        dark: bool,
        hover: Option<Action>,
        notify: bool,
        autostart: bool,
        twelve_hour: bool,
    ) -> Model {
        let kind = pricing::kind_at(now);
        let peak = kind.is_peak();
        let windows = pricing::window_list(now, 4);
        let end = windows[0].end;
        let current = if peak { 1 } else { 0 };
        let next = 1 - current;

        let zone_caption = match zone {
            Zone::Utc => "UTC · all windows in UTC".to_string(),
            Zone::Local => {
                let offset = local_offset_minutes(now);
                let sign = if offset < 0 { "\u{2212}" } else { "+" };
                let offset = offset.abs();
                let hours = offset / 60;
                let minutes = offset % 60;
                if minutes == 0 {
                    format!("Local time · GMT{sign}{hours}")
                } else {
                    format!("Local time · GMT{sign}{hours}:{minutes:02}")
                }
            }
        };

        let rows = windows
            .iter()
            .map(|window| {
                let range = if same_day(window.start, window.end, zone) {
                    format!(
                        "{} – {}",
                        hhmm(window.start, zone, twelve_hour),
                        hhmm(window.end, zone, twelve_hour)
                    )
                } else {
                    format!(
                        "{} – {}",
                        hhmm(window.start, zone, twelve_hour),
                        day_hhmm(window.end, zone, twelve_hour)
                    )
                };
                let meta = if window.current {
                    format!("{} left", pricing::format_away(window.end - now))
                } else {
                    pricing::format_duration(window.end - window.start)
                };
                WindowRow {
                    kind: window.kind,
                    range,
                    meta,
                    current: window.current,
                }
            })
            .collect();

        let rates = MODELS
            .iter()
            .map(|model| RateRow {
                name: model.name.to_string(),
                amounts: [
                    model.rates(current)[0].to_string(),
                    model.rates(current)[1].to_string(),
                    model.rates(current)[2].to_string(),
                ],
            })
            .collect();

        let next_rates = format!(
            "From {} · {}: {}",
            flip_label(end, now, zone, twelve_hour),
            if next == 1 { "peak" } else { "off-peak" },
            MODELS
                .iter()
                .map(|model| {
                    let rates = model.rates(next);
                    format!("{} {} / {} / {}", model.name, rates[0], rates[1], rates[2])
                })
                .collect::<Vec<_>>()
                .join(" · ")
        );

        Model {
            peak,
            zone,
            dark,
            zone_caption,
            badge: if peak {
                "Peak pricing".to_string()
            } else {
                "Off-peak · half price".to_string()
            },
            countdown: format!("{} left", pricing::format_clock(end - now)),
            until: format!(
                "{} starts {}",
                if peak { "Off-peak" } else { "Peak" },
                flip_label(end, now, zone, twelve_hour)
            ),
            segments: pricing::display_segments(
                now,
                match zone {
                    Zone::Utc => 0,
                    Zone::Local => local_offset_minutes(now),
                },
            ),
            now_minute: minute_of_day(now, zone),
            windows_caption: match zone {
                Zone::Utc => "Price windows · UTC".to_string(),
                Zone::Local => "Price windows · your time".to_string(),
            },
            windows: rows,
            rates_caption: format!("Paying now · {}", if peak { "peak" } else { "off-peak" }),
            rates_header: "per 1M tokens".to_string(),
            rates,
            next_rates,
            notify,
            autostart,
            twelve_hour,
            update_line: idle_update_line(),
            hover,
        }
    }

    fn idle_update_line() -> String {
        format!("v{VERSION} ↻")
    }

    fn status_update_line(status: &str) -> String {
        format!("v{VERSION} · {status}")
    }

    fn progress_update_line(next: &str) -> String {
        format!("v{VERSION} → v{next}…")
    }

    impl ModelRate {
        fn rates(&self, index: usize) -> &[&'static str; 3] {
            if index == 1 {
                &self.peak
            } else {
                &self.off
            }
        }
    }

    // ----------------------------------------------------------------------
    // Time and zone labels

    fn local_parts(secs: i64) -> (i64, i64, i64, i64, i64, i64) {
        let day = secs.div_euclid(86_400);
        let rest = secs.rem_euclid(86_400);
        let (year, month, date) = pricing::civil_from_days(day);
        let utc = SYSTEMTIME {
            wYear: year as u16,
            wMonth: month as u16,
            wDayOfWeek: 0,
            wDay: date as u16,
            wHour: (rest / 3_600) as u16,
            wMinute: (rest % 3_600 / 60) as u16,
            wSecond: (rest % 60) as u16,
            wMilliseconds: 0,
        };
        let mut local: SYSTEMTIME = unsafe { zeroed() };
        let converted = unsafe { SystemTimeToTzSpecificLocalTime(null(), &utc, &mut local) };
        if converted != 0 {
            (
                local.wYear as i64,
                local.wMonth as i64,
                local.wDay as i64,
                local.wHour as i64,
                local.wMinute as i64,
                local.wSecond as i64,
            )
        } else {
            (
                year,
                month,
                date,
                rest / 3_600,
                rest % 3_600 / 60,
                rest % 60,
            )
        }
    }

    fn parts(secs: i64, zone: Zone) -> (i64, i64, i64, i64, i64) {
        if zone == Zone::Utc {
            let day = secs.div_euclid(86_400);
            let rest = secs.rem_euclid(86_400);
            let (year, month, date) = pricing::civil_from_days(day);
            (year, month, date, rest / 3_600, rest % 3_600 / 60)
        } else {
            let (year, month, date, hour, minute, _) = local_parts(secs);
            (year, month, date, hour, minute)
        }
    }

    fn local_offset_minutes(secs: i64) -> i64 {
        let (year, month, date, hour, minute, second) = local_parts(secs);
        let wall = pricing::days_from_civil(year, month, date) * 86_400
            + hour * 3_600
            + minute * 60
            + second;
        (wall - secs) / 60
    }

    fn minute_of_day(secs: i64, zone: Zone) -> f32 {
        let (_, _, _, hour, minute) = parts(secs, zone);
        hour as f32 * 60.0 + minute as f32 + (secs.rem_euclid(60)) as f32 / 60.0
    }

    fn weekday_name((year, month, date, _, _): (i64, i64, i64, i64, i64)) -> &'static str {
        let index = (pricing::days_from_civil(year, month, date) + 3).rem_euclid(7);
        pricing::WEEKDAYS[index as usize]
    }

    /// "15:00" or "3:00 PM", per the card's own toggle rather than the locale,
    /// so both builds read the same way.
    fn hhmm(secs: i64, zone: Zone, twelve: bool) -> String {
        let (_, _, _, hour, minute) = parts(secs, zone);
        if !twelve {
            return format!("{hour:02}:{minute:02}");
        }
        let suffix = if hour < 12 { "AM" } else { "PM" };
        let hour12 = match hour % 12 {
            0 => 12,
            h => h,
        };
        format!("{hour12}:{minute:02} {suffix}")
    }

    fn day_hhmm(secs: i64, zone: Zone, twelve: bool) -> String {
        let value = parts(secs, zone);
        format!("{} {}", weekday_name(value), hhmm(secs, zone, twelve))
    }

    fn same_day(a: i64, b: i64, zone: Zone) -> bool {
        let (ay, am, ad, _, _) = parts(a, zone);
        let (by, bm, bd, _, _) = parts(b, zone);
        (ay, am, ad) == (by, bm, bd)
    }

    /// "Sat 04:00" when the flip crosses midnight, plain time otherwise.
    fn flip_label(secs: i64, from: i64, zone: Zone, twelve: bool) -> String {
        if same_day(secs, from, zone) {
            hhmm(secs, zone, twelve)
        } else {
            day_hhmm(secs, zone, twelve)
        }
    }

    // ----------------------------------------------------------------------
    // Window procedure

    unsafe extern "system" fn wndproc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match message {
            TRAY_MESSAGE => {
                // The low word carries the mouse message in the legacy callback
                // layout used when no icon version was requested.
                match lparam as u32 & 0xffff {
                    WM_LBUTTONUP | WM_RBUTTONUP | WM_CONTEXTMENU => {
                        with_app(|app| app.toggle_popup());
                    }
                    _ => {}
                }
                0
            }
            UPDATE_MESSAGE => {
                with_app(|app| app.handle_update_result());
                0
            }
            WM_TIMER => {
                match wparam {
                    TIMER_POPUP => {
                        with_app(|app| {
                            if app.shown {
                                app.show_popup(true);
                            }
                        });
                    }
                    _ => {
                        with_app(|app| app.refresh_tray());
                    }
                }
                0
            }
            WM_MOUSEMOVE => {
                let x = (lparam & 0xffff) as i16 as i32;
                let y = ((lparam >> 16) & 0xffff) as i16 as i32;
                with_app(|app| {
                    let hover = app.action_at(x, y);
                    if hover != app.hover {
                        app.hover = hover;
                        app.show_popup(true);
                    }
                    let cursor = if hover.is_some() { IDC_HAND } else { IDC_ARROW };
                    SetCursor(LoadCursorW(null_mut(), cursor));
                });
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: windows_sys::Win32::UI::Input::KeyboardAndMouse::TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                TrackMouseEvent(&mut track);
                0
            }
            WM_MOUSELEAVE => {
                with_app(|app| {
                    if app.hover.is_some() {
                        app.hover = None;
                        app.show_popup(true);
                    }
                });
                0
            }
            WM_LBUTTONUP => {
                let x = (lparam & 0xffff) as i16 as i32;
                let y = ((lparam >> 16) & 0xffff) as i16 as i32;
                with_app(|app| {
                    if let Some(action) = app.action_at(x, y) {
                        app.command(action);
                    }
                });
                0
            }
            WM_KEYDOWN => {
                if wparam == VK_ESCAPE {
                    with_app(|app| app.hide_popup());
                    0
                } else {
                    DefWindowProcW(hwnd, message, wparam, lparam)
                }
            }
            WM_ACTIVATE => {
                // The card is a flyout: clicking anywhere else dismisses it.
                if wparam as u32 & 0xffff == 0 {
                    with_app(|app| app.hide_popup());
                }
                0
            }
            WM_SETTINGCHANGE | WM_THEMECHANGED => {
                with_app(|app| {
                    let dark = system_is_dark();
                    if dark != app.dark {
                        app.dark = dark;
                        // The tray mark is drawn in a light or dark palette, so
                        // it has to be swapped along with the card.
                        app.refresh_tray();
                        if app.shown {
                            app.show_popup(true);
                        }
                    }
                });
                DefWindowProcW(hwnd, message, wparam, lparam)
            }
            WM_ENDSESSION => {
                // Logging off or shutting down: take the dot with us.
                if wparam != 0 {
                    with_app(|app| unsafe {
                        Shell_NotifyIconW(NIM_DELETE, &app.nid);
                        app.icon_added = false;
                    });
                }
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => {
                let created = TASKBAR_CREATED.load(Ordering::Relaxed);
                if created != 0 && message == created {
                    // Explorer restarted, so every tray icon was dropped.
                    with_app(|app| {
                        app.icon_added = false;
                        app.refresh_tray();
                    });
                    return 0;
                }
                DefWindowProcW(hwnd, message, wparam, lparam)
            }
        }
    }

    // ----------------------------------------------------------------------
    // Startup

    pub fn run() {
        // Per-monitor DPI awareness, so the card is crisp at any scale instead
        // of being bitmap-stretched by the shell.
        unsafe {
            SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }

        let args: Vec<String> = std::env::args().collect();
        // A tiny benchmark for the per-second path, so render-cost changes can
        // be measured instead of guessed at. Feature-gated so release builds do
        // not carry it.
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

        if let Some(index) = args.iter().position(|arg| arg == "--preview") {
            let Some(path) = args.get(index + 1) else {
                eprintln!(
                    "usage: DeepSeekPriceClock.exe --preview <file.bmp> \
                     [unix-seconds] [scale] [local|utc] [12h]"
                );
                return;
            };
            let now = args
                .get(index + 2)
                .and_then(|value| value.parse::<i64>().ok())
                .unwrap_or_else(now_secs);
            let scale = args
                .get(index + 3)
                .and_then(|value| value.parse::<f32>().ok())
                .unwrap_or(1.0);
            let zone = match args.get(index + 4).map(String::as_str) {
                Some("utc") => Zone::Utc,
                _ => Zone::Local,
            };
            // Optional fifth argument, so the 12-hour layout can be checked
            // without opening the card.
            let twelve = matches!(args.get(index + 5).map(String::as_str), Some("12h"));
            preview(path, now, scale, zone, twelve);
            return;
        }

        unsafe {
            let mutex_name = wide(MUTEX_NAME);
            let mutex = CreateMutexW(null(), 0, mutex_name.as_ptr());
            if mutex.is_null() {
                return;
            }
            if GetLastError() == ERROR_ALREADY_EXISTS {
                // One dot per session, exactly like the PowerShell script.
                CloseHandle(mutex);
                return;
            }

            let taskbar_created = RegisterWindowMessageW(wide(TASKBAR_CREATED_MESSAGE).as_ptr());
            TASKBAR_CREATED.store(taskbar_created, Ordering::Relaxed);

            let instance = GetModuleHandleW(null());
            let class_name = wide(WINDOW_CLASS);
            let window_class = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(wndproc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: instance,
                // The class icon is what Explorer and Alt-Tab fall back to;
                // the whale logo rather than a blank rectangle.
                hIcon: app_icon(32, 32),
                hCursor: null_mut(),
                hbrBackground: null_mut(),
                lpszMenuName: null(),
                lpszClassName: class_name.as_ptr(),
            };
            RegisterClassW(&window_class);

            let title = wide(APP_NAME);
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            if hwnd.is_null() {
                CloseHandle(mutex);
                return;
            }

            *APP.0.get() = Some(App::new(hwnd));
            with_app(|app| app.refresh_tray());

            let mut msg: MSG = zeroed();
            // GetMessageW returns 0 on WM_QUIT and -1 on error; either ends the loop.
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            if let Some(mut app) = (*APP.0.get()).take() {
                Shell_NotifyIconW(NIM_DELETE, &app.nid);
                app.icon.destroy();
            }
            CloseHandle(mutex);
        }
    }

    /// Time `build_model` + `paint` the way the one-second tick runs them.
    ///
    /// This is the whole per-tick cost apart from the final blit, and it is the
    /// only thing in the app that repeats, so it is the only thing worth
    /// measuring.
    #[cfg(feature = "bench")]
    fn bench(iterations: usize) {
        let mut surface = Surface::default();
        let now = now_secs();
        let scale = 1.25;

        for _ in 0..64 {
            let model = build_model(now, Zone::Local, true, None, true, false, false);
            if paint::paint(&mut surface, &model, scale).is_none() {
                eprintln!("paint failed during warm-up");
                return;
            }
        }

        let mut samples = Vec::with_capacity(iterations);
        for i in 0..iterations {
            let model = build_model(now + i as i64, Zone::Local, true, None, true, false, false);
            let started = Instant::now();
            let ok = paint::paint(&mut surface, &model, scale).is_some();
            samples.push(started.elapsed().as_nanos() as u64);
            if !ok {
                eprintln!("paint failed at iteration {i}");
                return;
            }
        }

        samples.sort_unstable();
        // Integer nanoseconds throughout: `{:.1}` would pull the float
        // formatter into the binary, which is ~34 KB on a build that otherwise
        // never formats a float.
        let at = |p: usize| samples[(samples.len() - 1) * p / 100];
        let mean = samples.iter().sum::<u64>() / samples.len() as u64;
        // What the per-repaint path used to pay for and no longer does.
        let calls = 200;
        let started = Instant::now();
        for _ in 0..calls {
            std::hint::black_box(autostart_enabled());
        }
        let registry_ns = started.elapsed().as_nanos() as u64 / calls as u64;
        let started = Instant::now();
        for _ in 0..calls {
            std::hint::black_box(dpi_scale_at_cursor());
        }
        let dpi_ns = started.elapsed().as_nanos() as u64 / calls as u64;
        println!("autostart_enabled {registry_ns} ns/call");
        println!("dpi_scale_at_cursor {dpi_ns} ns/call");

        println!("iterations {iterations}");
        println!(
            "mean {mean} ns   p50 {}   p95 {}   p99 {}   max {}",
            at(50),
            at(95),
            at(99),
            samples[samples.len() - 1]
        );
    }

    /// Render the card to BMP files without a window, for screenshots and for
    /// checking the layout on a machine that is not running Windows.
    fn preview(path: &str, now: i64, scale: f32, zone: Zone, twelve: bool) {
        let mut surface = Surface::default();
        for dark in [true, false] {
            let model = build_model(now, zone, dark, None, true, false, twelve);
            let Some(card) = paint::paint(&mut surface, &model, scale) else {
                eprintln!("could not render the card");
                return;
            };
            let file = if dark {
                path.to_string()
            } else if let Some(stem) = path.strip_suffix(".bmp") {
                format!("{stem}-light.bmp")
            } else {
                format!("{path}-light.bmp")
            };
            if card.save_bmp(&file) {
                println!("wrote {file}");
            } else {
                eprintln!("could not write {file}");
            }
        }
    }

    // ----------------------------------------------------------------------
    // Placement and DPI

    /// Put the card above the pointer, right edges roughly aligned like a tray
    /// flyout, and keep it inside the monitor's work area.
    fn place_card(card: &Card) -> (i32, i32) {
        unsafe {
            let mut point: POINT = zeroed();
            GetCursorPos(&mut point);
            let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
            let mut info: MONITORINFO = zeroed();
            info.cbSize = size_of::<MONITORINFO>() as u32;
            let work = if GetMonitorInfoW(monitor, &mut info) != 0 {
                info.rcWork
            } else {
                RECT {
                    left: 0,
                    top: 0,
                    right: 1920,
                    bottom: 1040,
                }
            };

            let card_w = card.card_w;
            let card_h = card.card_h;

            let mut left = point.x + 10 - card_w;
            let mut top = point.y - 10 - card_h;
            if top < work.top + 4 {
                top = point.y + 18;
            }
            left = left.clamp(work.left + 4, (work.right - card_w - 4).max(work.left + 4));
            top = top.clamp(work.top + 4, (work.bottom - card_h - 4).max(work.top + 4));
            (left, top)
        }
    }

    fn dpi_scale_at_cursor() -> f32 {
        unsafe {
            let mut point: POINT = zeroed();
            GetCursorPos(&mut point);
            let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
            let mut dpi_x = 96u32;
            let mut dpi_y = 96u32;
            if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) != 0 {
                dpi_x = GetDpiForSystem();
            }
            if dpi_x == 0 {
                dpi_x = 96;
            }
            (dpi_x as f32 / 96.0).clamp(0.75, 4.0)
        }
    }

    // ----------------------------------------------------------------------
    // Settings and autostart

    fn reg_read(name: &str, flag: u32) -> Option<Vec<u8>> {
        unsafe {
            let key = wide(SETTINGS_KEY);
            let value = wide(name);
            let mut size: u32 = 4;
            let mut data = vec![0u8; size as usize];
            let status = RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                value.as_ptr(),
                flag,
                null_mut(),
                data.as_mut_ptr() as *mut c_void,
                &mut size,
            );
            if status != ERROR_SUCCESS {
                return None;
            }
            data.truncate(size as usize);
            Some(data)
        }
    }

    fn read_dword(name: &str) -> Option<u32> {
        let data = reg_read(name, RRF_RT_REG_DWORD)?;
        (data.len() >= 4).then(|| u32::from_le_bytes([data[0], data[1], data[2], data[3]]))
    }

    fn write_dword(name: &str, value: u32) {
        unsafe {
            let key_name = wide(SETTINGS_KEY);
            let mut key = null_mut();
            if RegCreateKeyExW(
                HKEY_CURRENT_USER,
                key_name.as_ptr(),
                0,
                null(),
                0,
                KEY_SET_VALUE,
                null_mut(),
                &mut key,
                null_mut(),
            ) != ERROR_SUCCESS
            {
                return;
            }
            let value_name = wide(name);
            let data = value.to_le_bytes();
            RegSetValueExW(
                key,
                value_name.as_ptr(),
                0,
                REG_DWORD,
                data.as_ptr(),
                data.len() as u32,
            );
            RegCloseKey(key);
        }
    }

    fn system_is_dark() -> bool {
        unsafe {
            let key = wide(THEME_KEY);
            let value = wide("AppsUseLightTheme");
            let mut data: u32 = 1;
            let mut size: u32 = 4;
            let status = RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_DWORD,
                null_mut(),
                &mut data as *mut u32 as *mut c_void,
                &mut size,
            );
            // Windows always sets this; if it is missing, prefer the dark card,
            // which is the one the GNOME extension's screenshots show.
            status != ERROR_SUCCESS || data == 0
        }
    }

    /// The path currently registered to start with Windows, if any.
    ///
    /// The Run value holds an absolute path, so knowing that it merely exists
    /// is not enough: after the user unpacks a new version somewhere else, the
    /// old entry keeps pointing at the old file — or at nothing, if that file
    /// was deleted, in which case Windows fails silently at login.
    fn autostart_path() -> Option<String> {
        unsafe {
            let key = wide(RUN_KEY);
            let value = wide(RUN_VALUE);
            let mut size: u32 = 0;
            if RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_SZ,
                null_mut(),
                null_mut(),
                &mut size,
            ) != ERROR_SUCCESS
                || size == 0
            {
                return None;
            }
            let mut data = vec![0u8; size as usize];
            if RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_SZ,
                null_mut(),
                data.as_mut_ptr() as *mut c_void,
                &mut size,
            ) != ERROR_SUCCESS
            {
                return None;
            }
            // REG_SZ is UTF-16LE with a trailing NUL. Decoded by hand rather
            // than by casting the buffer to u16, which would be unaligned.
            let mut units: Vec<u16> = Vec::with_capacity(data.len() / 2);
            let mut at = 0;
            while at + 1 < data.len() {
                let unit = u16::from_le_bytes([data[at], data[at + 1]]);
                if unit == 0 {
                    break;
                }
                units.push(unit);
                at += 2;
            }
            let text = String::from_utf16_lossy(&units);
            let path = text.trim().trim_matches('"').trim();
            (!path.is_empty()).then(|| path.to_string())
        }
    }

    fn autostart_enabled() -> bool {
        autostart_path().is_some()
    }

    /// Point the Run entry at this copy if it currently names another one.
    ///
    /// This is what makes "download a new version, keep autostart on" behave the
    /// way people expect: the first time the new build runs, it claims the entry
    /// and the next login starts the new build.
    fn adopt_autostart(exe: &str) {
        if let Some(stored) = autostart_path() {
            if !stored.eq_ignore_ascii_case(exe) {
                set_autostart(exe, true);
            }
        }
    }

    fn set_autostart(exe: &str, enabled: bool) -> bool {
        unsafe {
            let key_name = wide(RUN_KEY);
            let mut key = null_mut();
            if RegOpenKeyExW(
                HKEY_CURRENT_USER,
                key_name.as_ptr(),
                0,
                KEY_SET_VALUE,
                &mut key,
            ) != ERROR_SUCCESS
            {
                return false;
            }
            let value_name = wide(RUN_VALUE);
            let ok = if enabled {
                let data: Vec<u16> = format!("\"{exe}\"").encode_utf16().chain([0]).collect();
                RegSetValueExW(
                    key,
                    value_name.as_ptr(),
                    0,
                    REG_SZ,
                    data.as_ptr() as *const u8,
                    (data.len() * size_of::<u16>()) as u32,
                ) == ERROR_SUCCESS
            } else {
                RegDeleteValueW(key, value_name.as_ptr()) == ERROR_SUCCESS
            };
            RegCloseKey(key);
            ok
        }
    }

    fn open_pricing_page() {
        open_url(PRICING_URL);
    }

    fn open_github_page() {
        open_url(GITHUB_URL);
    }

    fn open_url(url: &str) {
        unsafe {
            let verb = wide("open");
            let url = wide(url);
            ShellExecuteW(
                null_mut(),
                verb.as_ptr(),
                url.as_ptr(),
                null(),
                null(),
                windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
            );
        }
    }

    fn current_exe() -> String {
        let mut buffer = [0u16; 32_768];
        let length =
            unsafe { GetModuleFileNameW(null_mut(), buffer.as_mut_ptr(), buffer.len() as u32) }
                as usize;
        String::from_utf16_lossy(&buffer[..length])
    }

    // ----------------------------------------------------------------------
    // Self-update

    fn spawn_update_check(hwnd: usize) {
        std::thread::spawn(move || {
            let result = perform_update_check();
            if let Ok(mut slot) = UPDATE_RESULT.lock() {
                *slot = Some(result);
            }
            unsafe {
                PostMessageW(hwnd as HWND, UPDATE_MESSAGE, 0, 0);
            }
        });
    }

    fn perform_update_check() -> UpdateResult {
        let Some(json) = http_get(update::RELEASE_API_URL, 1_000_000) else {
            return UpdateResult::Failed;
        };
        let json = String::from_utf8_lossy(&json);
        let Some(tag) = update::release_tag(&json) else {
            return UpdateResult::Failed;
        };
        if !update::is_newer(&tag, VERSION) {
            return UpdateResult::UpToDate;
        }
        let url = update::asset_url(&tag, update::WINDOWS_ASSET);
        let Some(bytes) = http_get(&url, 32 * 1024 * 1024) else {
            return UpdateResult::Failed;
        };
        if bytes.len() < 1024 || !update::looks_like_pe(&bytes) {
            return UpdateResult::Failed;
        }
        let Some(dir) = local_appdata_dir().map(|p| p.join("DeepSeekPriceClock").join("updates"))
        else {
            return UpdateResult::Failed;
        };
        if std::fs::create_dir_all(&dir).is_err() {
            return UpdateResult::Failed;
        }
        let version = tag.trim_start_matches(['v', 'V']).to_string();
        let staged = dir.join(format!("DeepSeekPriceClock-{version}.exe"));
        if std::fs::write(&staged, &bytes).is_err() {
            return UpdateResult::Failed;
        }
        UpdateResult::Updated { version, staged }
    }

    struct WinHttpHandle(*mut c_void);

    impl Drop for WinHttpHandle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    WinHttpCloseHandle(self.0);
                }
            }
        }
    }

    /// Minimal HTTPS GET via WinHTTP (no extra crate): returns the body when
    /// the final response after redirects is HTTP 200.
    fn http_get(url: &str, max_bytes: usize) -> Option<Vec<u8>> {
        let rest = url
            .strip_prefix("https://")
            .or_else(|| url.strip_prefix("http://"))?;
        let (host, path) = match rest.find('/') {
            Some(index) => (&rest[..index], &rest[index..]),
            None => (rest, "/"),
        };
        let ua = format!("DeepSeekPriceClock/{VERSION}");
        let ua = wide(&ua);
        let host = wide(host);
        let verb = wide("GET");
        let path = wide(path);
        let headers = wide("Accept: application/vnd.github+json\r\n");

        unsafe {
            let session = WinHttpHandle(WinHttpOpen(
                ua.as_ptr(),
                WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                null(),
                null(),
                0,
            ));
            if session.0.is_null() {
                return None;
            }
            WinHttpSetTimeouts(session.0, 15_000, 15_000, 15_000, 30_000);
            let policy = WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS;
            WinHttpSetOption(
                session.0,
                WINHTTP_OPTION_REDIRECT_POLICY,
                &policy as *const u32 as *const c_void,
                size_of::<u32>() as u32,
            );
            let connect = WinHttpHandle(WinHttpConnect(
                session.0,
                host.as_ptr(),
                INTERNET_DEFAULT_HTTPS_PORT,
                0,
            ));
            if connect.0.is_null() {
                return None;
            }
            let request = WinHttpHandle(WinHttpOpenRequest(
                connect.0,
                verb.as_ptr(),
                path.as_ptr(),
                null(),
                null(),
                null(),
                WINHTTP_FLAG_SECURE,
            ));
            if request.0.is_null() {
                return None;
            }
            if WinHttpSendRequest(
                request.0,
                headers.as_ptr(),
                (headers.len() - 1) as u32,
                null(),
                0,
                0,
                0,
            ) == 0
            {
                return None;
            }
            if WinHttpReceiveResponse(request.0, null_mut()) == 0 {
                return None;
            }
            let mut status: u32 = 0;
            let mut size = size_of::<u32>() as u32;
            if WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                &mut status as *mut u32 as *mut c_void,
                &mut size,
                null_mut(),
            ) == 0
                || status != 200
            {
                return None;
            }
            let mut expected_length: u32 = 0;
            let mut length_size = size_of::<u32>() as u32;
            if WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                &mut expected_length as *mut u32 as *mut c_void,
                &mut length_size,
                null_mut(),
            ) == 0
            {
                expected_length = 0;
            }
            let mut out = Vec::new();
            loop {
                let mut available: u32 = 0;
                if WinHttpQueryDataAvailable(request.0, &mut available) == 0 {
                    return None;
                }
                if available == 0 {
                    break;
                }
                if out.len().saturating_add(available as usize) > max_bytes {
                    return None;
                }
                let start = out.len();
                out.resize(start + available as usize, 0);
                let mut read: u32 = 0;
                if WinHttpReadData(
                    request.0,
                    out[start..].as_mut_ptr() as *mut c_void,
                    available,
                    &mut read,
                ) == 0
                {
                    return None;
                }
                if read == 0 {
                    break;
                }
                out.truncate(start + read as usize);
            }
            if expected_length != 0 && out.len() != expected_length as usize {
                return None;
            }
            Some(out)
        }
    }

    fn local_appdata_dir() -> Option<PathBuf> {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("USERPROFILE")
                    .map(|home| PathBuf::from(home).join("AppData").join("Local"))
            })
    }

    fn ps_quote(value: &str) -> String {
        value.replace('\'', "''")
    }

    /// Wait for this process to exit, swap in the downloaded exe (falling back
    /// to a writable per-user copy if the current folder is protected), and
    /// start the new build. A hidden PowerShell script does the swap because a
    /// running Windows executable cannot overwrite itself.
    fn apply_update(staged: &Path, exe: &str) -> bool {
        let dir = local_appdata_dir()
            .map(|p| p.join("DeepSeekPriceClock"))
            .unwrap_or_else(std::env::temp_dir);
        if std::fs::create_dir_all(&dir).is_err() {
            return false;
        }
        let script_path = dir.join("apply-update.ps1");
        let fallback = dir.join("DeepSeekPriceClock.exe");
        let pid = std::process::id();
        let script = format!(
            r#"$ErrorActionPreference = 'SilentlyContinue'
$deadline = (Get-Date).AddSeconds(30)
while (Get-Process -Id {pid} -ErrorAction SilentlyContinue) {{
    if ((Get-Date) -gt $deadline) {{ exit 1 }}
    Start-Sleep -Milliseconds 200
}}
$staged = '{staged}'
$target = '{target}'
$fallback = '{fallback}'
New-Item -ItemType Directory -Force -Path (Split-Path -Parent $fallback) | Out-Null
if (Test-Path -LiteralPath $target) {{
    $old = $target + '.old'
    Remove-Item -LiteralPath $old -Force -ErrorAction SilentlyContinue
    try {{
        Move-Item -LiteralPath $target -Destination $old -Force -ErrorAction Stop
        try {{
            Move-Item -LiteralPath $staged -Destination $target -Force -ErrorAction Stop
            Remove-Item -LiteralPath $old -Force -ErrorAction SilentlyContinue
            Start-Process -FilePath $target
            exit
        }} catch {{
            Move-Item -LiteralPath $old -Destination $target -Force -ErrorAction SilentlyContinue
        }}
    }} catch {{}}
}}
try {{
    Copy-Item -LiteralPath $staged -Destination $fallback -Force -ErrorAction Stop
    Remove-Item -LiteralPath $staged -Force -ErrorAction SilentlyContinue
    Start-Process -FilePath $fallback
    exit
}} catch {{}}
if (Test-Path -LiteralPath $target) {{ Start-Process -FilePath $target }}
"#,
            pid = pid,
            staged = ps_quote(&staged.to_string_lossy()),
            target = ps_quote(exe),
            fallback = ps_quote(&fallback.to_string_lossy()),
        );
        if std::fs::write(&script_path, script).is_err() {
            return false;
        }
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-WindowStyle",
                "Hidden",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ])
            .arg(&script_path)
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .is_ok()
    }

    // ----------------------------------------------------------------------
    // Drawing the tray icon

    // ----------------------------------------------------------------------
    // Icons

    /// The DeepSeek whale, as bare alpha masks rasterised from
    /// `assets/deepseek_logo.svg` by `windows/tools/make-icons.py`.
    ///
    /// Masks rather than finished icons: ~11 KB for the whole ladder instead of
    /// pre-coloured multi-size .ico files, and the colour can be chosen at
    /// runtime, so the mark turns green/red and follows the taskbar's light or
    /// dark theme without another copy of the artwork per combination. The
    /// ladder covers every tray size Windows asks for from 100 % to 400 %
    /// scaling, so an in-between size is a small downscale, never an upscale.
    const TRAY_MASKS: &[(i32, &[u8])] = &[
        (16, include_bytes!("../assets/deepseek-16.mask")),
        (20, include_bytes!("../assets/deepseek-20.mask")),
        (24, include_bytes!("../assets/deepseek-24.mask")),
        (28, include_bytes!("../assets/deepseek-28.mask")),
        (32, include_bytes!("../assets/deepseek-32.mask")),
        (40, include_bytes!("../assets/deepseek-40.mask")),
        (48, include_bytes!("../assets/deepseek-48.mask")),
        (64, include_bytes!("../assets/deepseek-64.mask")),
    ];

    /// The exe/window icon has to be a real .ico: Explorer and Alt-Tab read it
    /// out of the PE resources, which `build.rs` bakes in.
    const APP_ICON: &[u8] = include_bytes!("../assets/app.ico");

    /// Green off-peak, red peak, in the two palettes `stylesheet.css` uses.
    fn state_rgb(peak: bool, dark: bool) -> (u8, u8, u8) {
        match (peak, dark) {
            (true, true) => (0xFF, 0x7B, 0x72),
            (true, false) => (0xCF, 0x22, 0x2E),
            (false, true) => (0x57, 0xE3, 0x89),
            (false, false) => (0x1A, 0x7F, 0x37),
        }
    }

    /// The mask closest to `want`, preferring the largest one that still fits
    /// so a downscale is never worse than necessary.
    fn tray_mask(want: i32) -> (i32, &'static [u8]) {
        let mut best = TRAY_MASKS[0];
        for frame in TRAY_MASKS {
            if frame.0 <= want {
                best = *frame;
            }
        }
        if want < TRAY_MASKS[0].0 {
            best = TRAY_MASKS[0];
        }
        best
    }

    /// Tint an alpha mask into a single-size HICON.
    fn icon_from_mask(alpha: &[u8], size: i32, rgb: (u8, u8, u8)) -> HICON {
        unsafe {
            let header = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: -size, // top-down rows
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            };
            let info = BITMAPINFO {
                bmiHeader: header,
                bmiColors: [RGBQUAD {
                    rgbBlue: 0,
                    rgbGreen: 0,
                    rgbRed: 0,
                    rgbReserved: 0,
                }],
            };
            let mut bits: *mut c_void = null_mut();
            let colour: HBITMAP =
                CreateDIBSection(null_mut(), &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if colour.is_null() || bits.is_null() {
                return null_mut();
            }

            let pixels =
                std::slice::from_raw_parts_mut(bits as *mut u8, (size * size * 4) as usize);
            for (i, &a) in alpha.iter().take((size * size) as usize).enumerate() {
                let o = i * 4;
                pixels[o] = rgb.2; // B
                pixels[o + 1] = rgb.1; // G
                pixels[o + 2] = rgb.0; // R
                pixels[o + 3] = a;
            }

            // 1 bpp AND mask, four bytes per 32 px row; zero means "use alpha".
            let mask_row = (((size + 31) / 32) * 4) as usize;
            let mask_bits = vec![0u8; mask_row * size as usize];
            let mask = CreateBitmap(size, size, 1, 1, mask_bits.as_ptr() as *const c_void);
            if mask.is_null() {
                DeleteObject(colour);
                return null_mut();
            }
            let icon_info = ICONINFO {
                fIcon: 1,
                xHotspot: 0,
                yHotspot: 0,
                hbmMask: mask,
                hbmColor: colour,
            };
            let icon = CreateIconIndirect(&icon_info);

            // The icon keeps its own copy, so both bitmaps go now.
            DeleteObject(colour);
            DeleteObject(mask);
            icon
        }
    }

    /// The tray icon, rebuilt only when its size, state or theme changes.
    ///
    /// One HICON is alive at a time: at 100 % scaling the tray wants 16 px, so
    /// building all four colour variants up front would waste three icons and
    /// leave them looking soft at any other DPI.
    struct TrayIcon {
        current: HICON,
        state: Option<(bool, bool, i32)>,
    }

    impl TrayIcon {
        fn new() -> TrayIcon {
            TrayIcon {
                current: null_mut(),
                state: None,
            }
        }

        fn get(&mut self, peak: bool, dark: bool) -> HICON {
            let want = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16);
            let key = (peak, dark, want);
            if self.state == Some(key) && !self.current.is_null() {
                return self.current;
            }
            // Built once per state/theme/DPI change, not per tick: the tray
            // icon is cached below and only replaced when one of those flips.
            let (size, alpha) = tray_mask(want);
            let fresh = icon_from_mask(alpha, size, state_rgb(peak, dark));
            if fresh.is_null() {
                // Keep the old icon rather than blanking the tray.
                return self.current;
            }
            if !self.current.is_null() {
                unsafe { DestroyIcon(self.current) };
            }
            self.current = fresh;
            self.state = Some(key);
            fresh
        }

        fn destroy(&mut self) {
            if !self.current.is_null() {
                unsafe { DestroyIcon(self.current) };
                self.current = null_mut();
            }
            self.state = None;
        }
    }

    /// The icon Windows shows for the window and in Alt-Tab / the taskbar.
    fn app_icon(cx: i32, cy: i32) -> HICON {
        unsafe {
            let offset = LookupIconIdFromDirectoryEx(APP_ICON.as_ptr(), 1, cx, cy, LR_DEFAULTCOLOR);
            if offset <= 0 {
                return null_mut();
            }
            let start = offset as usize;
            if start >= APP_ICON.len() {
                return null_mut();
            }
            CreateIconFromResourceEx(
                APP_ICON.as_ptr().add(start),
                (APP_ICON.len() - start) as u32,
                1,
                0x0003_0000, // RT_ICON version
                cx,
                cy,
                LR_DEFAULTCOLOR,
            )
        }
    }

    // ----------------------------------------------------------------------
    // Small helpers

    fn now_secs() -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_secs() as i64)
            .unwrap_or(0)
    }

    fn now_ms() -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_millis() as i64)
            .unwrap_or(0)
    }

    /// NUL-terminated UTF-16 for the wide Win32 calls.
    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    /// Fixed-size, NUL-padded UTF-16 field such as `szTip` or `szInfo`.
    fn fixed_text<const N: usize>(text: &str) -> [u16; N] {
        let mut out = [0u16; N];
        for (slot, unit) in out.iter_mut().take(N - 1).zip(text.encode_utf16()) {
            *slot = unit;
        }
        out
    }
}
