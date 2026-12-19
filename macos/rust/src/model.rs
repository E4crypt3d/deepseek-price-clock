//! Platform-neutral card model for DeepSeek Price Clock.
//!
//! Turns a Unix timestamp into the strings and timeline segments the macOS card
//! draws. Everything here is plain Rust and timezone math, so it is tested on
//! every platform.

use crate::pricing::{self, Kind};

/// Clicks the card understands. Anything else is not interactive.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    ZoneLocal,
    ZoneUtc,
    ToggleNotify,
    ToggleAutostart,
    Clock24,
    Clock12,
    OpenPricing,
    OpenGithub,
    /// The tiny version/update pill in the header.
    CheckUpdates,
    Quit,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Zone {
    Local,
    Utc,
}

/// One row of the upcoming-price-window list.
pub struct WindowRow {
    pub kind: Kind,
    pub range: String,
    pub meta: String,
    pub current: bool,
}

/// One model's three current rates: input, cached input, output.
pub struct RateRow {
    pub name: String,
    pub amounts: [String; 3],
}

/// Everything the card shows, already formatted for the painter.
pub struct Model {
    pub peak: bool,
    pub zone: Zone,
    pub dark: bool,
    pub zone_caption: String,
    pub badge: String,
    pub countdown: String,
    pub until: String,
    pub segments: Vec<pricing::Segment>,
    /// Minute of the displayed day, 0..1440, where the "now" line goes.
    pub now_minute: f32,
    pub windows_caption: String,
    pub windows: Vec<WindowRow>,
    pub rates_caption: String,
    pub rates_header: String,
    pub rates: Vec<RateRow>,
    pub next_rates: String,
    pub notify: bool,
    pub autostart: bool,
    pub twelve_hour: bool,
    /// Tiny header line: current version and the check/update status.
    pub update_line: String,
    pub hover: Option<Action>,
}

struct ModelRate {
    name: &'static str,
    off: [&'static str; 3],
    peak: [&'static str; 3],
}

impl ModelRate {
    fn rates(&self, peak: bool) -> &[&'static str; 3] {
        if peak {
            &self.peak
        } else {
            &self.off
        }
    }
}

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

/// Build card content for `now`. `offset_minutes` is the local timezone offset
/// at `now` (ignored for the UTC view); using one offset for the whole card is
/// consistent on all but the DST-transition hour, and keeps the hot path free
/// of timezone lookups.
#[allow(clippy::too_many_arguments)]
pub fn build_model(
    now: i64,
    offset_minutes: i64,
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
    let next_peak = !peak;

    let offset_for = |z: Zone| match z {
        Zone::Utc => 0,
        Zone::Local => offset_minutes,
    };

    let zone_caption = match zone {
        Zone::Utc => "UTC · all windows in UTC".to_string(),
        Zone::Local => {
            let offset = offset_minutes;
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
            let range = if same_day(window.start, window.end, zone, offset_minutes) {
                format!(
                    "{} – {}",
                    hhmm(window.start, zone, offset_minutes, twelve_hour),
                    hhmm(window.end, zone, offset_minutes, twelve_hour)
                )
            } else {
                format!(
                    "{} – {}",
                    hhmm(window.start, zone, offset_minutes, twelve_hour),
                    day_hhmm(window.end, zone, offset_minutes, twelve_hour)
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
                model.rates(peak)[0].to_string(),
                model.rates(peak)[1].to_string(),
                model.rates(peak)[2].to_string(),
            ],
        })
        .collect();

    let next_rates = format!(
        "From {} · {}: {}",
        flip_label(end, now, zone, offset_minutes, twelve_hour),
        if next_peak { "peak" } else { "off-peak" },
        MODELS
            .iter()
            .map(|model| {
                let rates = model.rates(next_peak);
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
            flip_label(end, now, zone, offset_minutes, twelve_hour)
        ),
        segments: pricing::display_segments(now, offset_for(zone)),
        now_minute: minute_of_day(now, zone, offset_minutes),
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
        update_line: format!("v{} ↻", env!("CARGO_PKG_VERSION")),
        hover,
    }
}

fn parts(secs: i64, zone: Zone, offset_minutes: i64) -> (i64, i64, i64, i64, i64) {
    let shifted = match zone {
        Zone::Utc => secs,
        Zone::Local => secs + offset_minutes * 60,
    };
    let day = shifted.div_euclid(86_400);
    let rest = shifted.rem_euclid(86_400);
    let (year, month, date) = pricing::civil_from_days(day);
    (year, month, date, rest / 3_600, rest % 3_600 / 60)
}

fn minute_of_day(secs: i64, zone: Zone, offset_minutes: i64) -> f32 {
    let shifted = match zone {
        Zone::Utc => secs,
        Zone::Local => secs + offset_minutes * 60,
    };
    let rest = shifted.rem_euclid(86_400);
    (rest / 60) as f32 + (rest % 60) as f32 / 60.0
}

fn weekday_name((year, month, date, _, _): (i64, i64, i64, i64, i64)) -> &'static str {
    let index = (pricing::days_from_civil(year, month, date) + 3).rem_euclid(7);
    pricing::WEEKDAYS[index as usize]
}

/// "15:00" or "3:00 PM", per the card's own toggle rather than the locale,
/// so both builds read the same way.
fn hhmm(secs: i64, zone: Zone, offset_minutes: i64, twelve: bool) -> String {
    let (_, _, _, hour, minute) = parts(secs, zone, offset_minutes);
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

fn day_hhmm(secs: i64, zone: Zone, offset_minutes: i64, twelve: bool) -> String {
    let value = parts(secs, zone, offset_minutes);
    format!(
        "{} {}",
        weekday_name(value),
        hhmm(secs, zone, offset_minutes, twelve)
    )
}

fn same_day(a: i64, b: i64, zone: Zone, offset_minutes: i64) -> bool {
    let (ay, am, ad, _, _) = parts(a, zone, offset_minutes);
    let (by, bm, bd, _, _) = parts(b, zone, offset_minutes);
    (ay, am, ad) == (by, bm, bd)
}

/// "Sat 04:00" when the flip crosses midnight, plain time otherwise.
fn flip_label(secs: i64, from: i64, zone: Zone, offset_minutes: i64, twelve: bool) -> String {
    if same_day(secs, from, zone, offset_minutes) {
        hhmm(secs, zone, offset_minutes, twelve)
    } else {
        day_hhmm(secs, zone, offset_minutes, twelve)
    }
}

/// Delay until the next tray refresh: capped at `cap_ms` (20 s), but when the
/// next flip is closer than that it wakes 50 ms after the flip instead of
/// waiting out the interval.
pub fn refresh_delay_ms(now_ms: i64, next_switch_secs: i64, cap_ms: i64) -> i64 {
    let until = next_switch_secs.saturating_mul(1000).saturating_sub(now_ms);
    (until + 50).clamp(50, cap_ms.max(50))
}

/// Timestamp in Unix seconds, resolved from the system clock.
pub fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(iso: &str) -> i64 {
        let year: i64 = iso[0..4].parse().unwrap();
        let month: i64 = iso[5..7].parse().unwrap();
        let day: i64 = iso[8..10].parse().unwrap();
        let hour: i64 = iso[11..13].parse().unwrap();
        let minute: i64 = iso[14..16].parse().unwrap();
        pricing::days_from_civil(year, month, day) * 86400 + hour * 3600 + minute * 60
    }

    #[test]
    fn model_tracks_the_pricing_window() {
        let peak = at("2026-11-24T02:00:00Z");
        let m = build_model(peak, 0, Zone::Utc, true, None, true, false, false);
        assert!(m.peak);
        assert_eq!(m.badge, "Peak pricing");
        assert_eq!(m.rates_caption, "Paying now · peak");
        assert_eq!(m.rates[0].amounts, ["$0.30", "$0.006", "$1.20"]);
        assert_eq!(m.countdown, "2:00:00 left");
        assert!(m.until.contains("Off-peak starts 04:00"));
        assert_eq!(m.windows.len(), 4);
        assert!(m.windows[0].current);
        assert_eq!(m.windows[0].kind, Kind::Peak);
    }

    #[test]
    fn local_offset_and_twelve_hour_toggle() {
        // 09:30 UTC is 17:30 at GMT+8 and still inside the 06:00–10:00 peak.
        let now = at("2026-11-24T09:30:00Z");
        let m = build_model(now, 480, Zone::Local, false, None, false, true, true);
        assert!(m.peak);
        assert_eq!(m.zone_caption, "Local time · GMT+8");
        assert_eq!(m.until, "Off-peak starts 6:00 PM");
        assert_eq!(m.countdown, "0:30:00 left");
        assert_eq!(m.now_minute, 17.0 * 60.0 + 30.0);
        assert_eq!(m.rates[0].amounts, ["$0.30", "$0.006", "$1.20"]);
    }

    #[test]
    fn midnight_crossing_label_has_day_name() {
        // Friday 09:30 UTC at GMT-5 is Friday 04:30; next flip is 10:00 UTC
        // Friday, still Friday local at 05:00, so try GMT+8: Friday 17:30,
        // next flip 10:00 UTC is Friday 18:00. Use a flip that crosses midnight:
        // at 00:30 GMT+8 (16:30 UTC Thursday), next flip 01:00 UTC Friday is
        // 09:00 Friday local; at 23:30 GMT+8 (15:30 UTC) next flip 01:00 UTC
        // is 09:00 next day. Pick GMT-6: 16:30 UTC is 10:30; 01:00 UTC next
        // day is 19:00 previous day? Simpler: UTC-5 at 03:30 UTC (22:30 local),
        // next flip 04:00 UTC = 23:00 local same day; UTC+2 at 23:30 local =
        // 21:30 UTC, next flip 01:00 UTC = 03:00 next day.
        let now = at("2026-11-24T21:30:00Z"); // Tuesday off-peak
        let m = build_model(now, 120, Zone::Local, true, None, false, false, false);
        assert!(!m.peak);
        assert_eq!(m.until, "Peak starts Wed 03:00");
    }

    #[test]
    fn refresh_delay_tracks_the_next_flip() {
        assert_eq!(refresh_delay_ms(0, 100, 20_000), 20_000);
        assert_eq!(refresh_delay_ms(100_000 - 500, 100, 20_000), 550);
        assert_eq!(refresh_delay_ms(100_000 + 200, 100, 20_000), 50);
        assert_eq!(refresh_delay_ms(0, 5, 20_000), 5_050);
        assert!(refresh_delay_ms(i64::MAX - 10, 0, 20_000) >= 50);
    }

    #[test]
    fn negative_offset_caption() {
        let now = at("2026-11-24T02:00:00Z");
        let m = build_model(now, -300, Zone::Local, false, None, false, false, false);
        assert_eq!(m.zone_caption, "Local time · GMT\u{2212}5");
        // 21:00 previous day
        assert_eq!(m.now_minute, 21.0 * 60.0);
        assert!(m.windows[0].range.contains("20:00 – 23:00"));
    }
}
