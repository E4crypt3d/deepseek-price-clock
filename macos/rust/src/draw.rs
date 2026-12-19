//! The macOS card: layout and AppKit drawing.
//!
//! The layout mirrors `windows/rust/src/paint.rs` so the three clocks read the
//! same, but it draws in points with AppKit/CoreGraphics, so Retina scaling is
//! handled by the system and the card stays a native vector surface.

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol};
use objc2::{
    define_class, msg_send, AllocAnyThread, DefinedClass, MainThreadMarker, MainThreadOnly,
};
use objc2_app_kit::{
    NSBezierPath, NSColor, NSEvent, NSFont, NSFontAttributeName, NSFontWeightBold,
    NSFontWeightRegular, NSFontWeightSemibold, NSForegroundColorAttributeName, NSGraphicsContext,
    NSImage, NSStringDrawing, NSStringDrawingOptions, NSStringNSExtendedStringDrawing,
    NSTrackingArea, NSTrackingAreaOptions, NSView,
};
use objc2_foundation::{NSData, NSDictionary, NSPoint, NSRect, NSSize, NSString};

use crate::macos::with_app;
use deepseek_price_clock_macos::model::{Action, Model, Zone};
use deepseek_price_clock_macos::pricing::Kind;

pub const CARD_W: f64 = 400.0;

/// A point-space rectangle. The card never scales its own coordinates: AppKit
/// maps points to device pixels for the screen's backing scale.
#[derive(Clone, Copy, Debug)]
pub struct RectF {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl RectF {
    fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        RectF { x, y, w, h }
    }
    pub fn right(&self) -> f64 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f64 {
        self.y + self.h
    }
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    fn inset(&self, dx: f64, dy: f64) -> Self {
        RectF {
            x: self.x + dx,
            y: self.y + dy,
            w: (self.w - dx * 2.0).max(0.0),
            h: (self.h - dy * 2.0).max(0.0),
        }
    }
    fn ns(&self) -> NSRect {
        NSRect::new(NSPoint::new(self.x, self.y), NSSize::new(self.w, self.h))
    }
}

#[derive(Clone, Copy)]
struct Ink {
    r: f64,
    g: f64,
    b: f64,
    a: f64,
}

impl Ink {
    fn alpha(&self, a: f64) -> Ink {
        Ink { a, ..*self }
    }
    fn color(&self) -> Retained<NSColor> {
        NSColor::colorWithSRGBRed_green_blue_alpha(self.r, self.g, self.b, self.a)
    }
}

const fn ink(r: u8, g: u8, b: u8) -> Ink {
    Ink {
        r: r as f64 / 255.0,
        g: g as f64 / 255.0,
        b: b as f64 / 255.0,
        a: 1.0,
    }
}

#[derive(Clone, Copy)]
struct Palette {
    card: Ink,
    border: Ink,
    title: Ink,
    strong: Ink,
    muted: Ink,
    faint: Ink,
    off: Ink,
    peak: Ink,
    toggle_bg: Ink,
    toggle_fg: Ink,
    toggle_active_bg: Ink,
    toggle_active_fg: Ink,
    row_hover: Ink,
    track_bg: Ink,
    switch_off: Ink,
    switch_on: Ink,
    knob: Ink,
}

fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            card: ink(36, 36, 36),
            border: ink(255, 255, 255).alpha(0.10),
            title: ink(255, 255, 255),
            strong: ink(230, 230, 230),
            muted: ink(176, 176, 176),
            faint: ink(138, 138, 138),
            off: ink(87, 227, 137),
            peak: ink(255, 123, 114),
            toggle_bg: ink(255, 255, 255).alpha(0.08),
            toggle_fg: ink(208, 208, 208),
            toggle_active_bg: ink(87, 227, 137).alpha(0.28),
            toggle_active_fg: ink(255, 255, 255),
            row_hover: ink(255, 255, 255).alpha(0.06),
            track_bg: ink(255, 255, 255).alpha(0.05),
            switch_off: ink(255, 255, 255).alpha(0.16),
            switch_on: ink(53, 132, 228),
            knob: ink(246, 245, 244),
        }
    } else {
        Palette {
            card: ink(250, 250, 250),
            border: ink(0, 0, 0).alpha(0.12),
            title: ink(28, 28, 28),
            strong: ink(36, 41, 47),
            muted: ink(87, 96, 106),
            faint: ink(110, 119, 129),
            off: ink(26, 127, 55),
            peak: ink(207, 34, 46),
            toggle_bg: ink(0, 0, 0).alpha(0.06),
            toggle_fg: ink(36, 41, 47),
            toggle_active_bg: ink(26, 127, 55).alpha(0.18),
            toggle_active_fg: ink(15, 46, 24),
            row_hover: ink(0, 0, 0).alpha(0.05),
            track_bg: ink(0, 0, 0).alpha(0.05),
            switch_off: ink(0, 0, 0).alpha(0.16),
            switch_on: ink(28, 113, 216),
            knob: ink(255, 255, 255),
        }
    }
}

/// Fonts are built once on the main thread and reused for the life of the app;
/// a one-second repaint does no font-family lookup.
pub struct Fonts {
    big: Retained<NSFont>,
    title: Retained<NSFont>,
    badge: Retained<NSFont>,
    body: Retained<NSFont>,
    strong: Retained<NSFont>,
    caption: Retained<NSFont>,
    tiny: Retained<NSFont>,
    pill: Retained<NSFont>,
    /// Pill widths are constant for the life of the app; measuring them once
    /// keeps the per-second layout from allocating four strings + attribute
    /// dictionaries on every repaint.
    local_w: f64,
    utc_w: f64,
    h24_w: f64,
    h12_w: f64,
}

const PILL_PAD: f64 = 9.0;

impl Fonts {
    pub fn new() -> Fonts {
        let bold = unsafe { NSFontWeightBold };
        let semibold = unsafe { NSFontWeightSemibold };
        let regular = unsafe { NSFontWeightRegular };
        let sys = |size: f64, weight: f64| NSFont::systemFontOfSize_weight(size, weight);
        let pill = sys(11.5, regular);
        let local_w = measure_width(&pill, "Local") + PILL_PAD * 2.0;
        let utc_w = measure_width(&pill, "UTC") + PILL_PAD * 2.0;
        let h24_w = measure_width(&pill, "24h") + PILL_PAD * 2.0;
        let h12_w = measure_width(&pill, "12h") + PILL_PAD * 2.0;
        Fonts {
            big: sys(30.0, bold),
            title: sys(15.0, bold),
            badge: sys(13.5, semibold),
            body: sys(13.0, regular),
            strong: sys(13.0, semibold),
            caption: sys(12.0, regular),
            tiny: sys(11.0, regular),
            pill,
            local_w,
            utc_w,
            h24_w,
            h12_w,
        }
    }
}

fn obj_ref<T>(value: &T) -> &AnyObject {
    // SAFETY: only called with Objective-C objects from objc2.
    unsafe { &*(value as *const T as *const AnyObject) }
}

fn attrs(font: &NSFont, color: &NSColor) -> Retained<NSDictionary<NSString, AnyObject>> {
    let font_key = unsafe { NSFontAttributeName };
    let color_key = unsafe { NSForegroundColorAttributeName };
    NSDictionary::from_slices(&[font_key, color_key], &[obj_ref(font), obj_ref(color)])
}

fn measure_width(font: &NSFont, text: &str) -> f64 {
    let string = NSString::from_str(text);
    let dict = attrs(font, &NSColor::whiteColor());
    unsafe { string.sizeWithAttributes(Some(&dict)).width }
}

fn measure_wrapped(font: &NSFont, text: &str, width: f64) -> f64 {
    let string = NSString::from_str(text);
    let dict = attrs(font, &NSColor::whiteColor());
    let bounds = unsafe {
        string.boundingRectWithSize_options_attributes_context(
            NSSize::new(width, 10_000.0),
            NSStringDrawingOptions::UsesLineFragmentOrigin
                | NSStringDrawingOptions::UsesFontLeading,
            Some(&dict),
            None,
        )
    };
    bounds.size.height.ceil().max(14.0)
}

#[derive(Clone, Copy)]
enum Align {
    Left,
    Center,
    Right,
}

fn draw_text(text: &str, font: &NSFont, color: &NSColor, rect: RectF, align: Align) {
    let string = NSString::from_str(text);
    let dict = attrs(font, color);
    let size = unsafe { string.sizeWithAttributes(Some(&dict)) };
    let x = match align {
        Align::Left => rect.x,
        Align::Center => rect.x + (rect.w - size.width) / 2.0,
        Align::Right => rect.right() - size.width,
    };
    let y = rect.y + (rect.h - size.height) / 2.0;
    unsafe {
        string.drawAtPoint_withAttributes(NSPoint::new(x, y), Some(&dict));
    }
}

fn draw_wrapped(text: &str, font: &NSFont, color: &NSColor, rect: RectF) {
    let string = NSString::from_str(text);
    let dict = attrs(font, color);
    unsafe {
        string.drawWithRect_options_attributes_context(
            rect.ns(),
            NSStringDrawingOptions::UsesLineFragmentOrigin
                | NSStringDrawingOptions::UsesFontLeading,
            Some(&dict),
            None,
        );
    }
}

/// Layout for one frame, including hit areas. All measurements come from the
/// same fonts the painter uses, so pills and wrapped text fit exactly.
pub struct Plan {
    pub card_w: f64,
    pub card_h: f64,
    pub radius: f64,
    title: RectF,
    local: RectF,
    utc: RectF,
    clock24: RectF,
    clock12: RectF,
    /// Tiny version/update pill between the zone caption and the format pills.
    update: RectF,
    zone: RectF,
    dot: (f64, f64),
    badge: RectF,
    count: RectF,
    until: RectF,
    bar: RectF,
    ticks: RectF,
    windows_caption: RectF,
    window_rows: Vec<(RectF, RectF, RectF)>,
    rates_caption: RectF,
    rates_header: RectF,
    rate_rows: Vec<(RectF, [RectF; 3])>,
    next_rates: RectF,
    separator: RectF,
    switch_rows: Vec<(Action, RectF, RectF)>,
    link_row: RectF,
    quit_row: RectF,
    link: RectF,
    github: RectF,
    quit: RectF,
    pub hits: Vec<(Action, RectF)>,
}

pub fn layout(model: &Model, fonts: &Fonts) -> Plan {
    let pad = 18.0;
    let card_w = CARD_W;
    let content_w = card_w - pad * 2.0;
    let right = card_w - pad;
    let mut y = 16.0;
    let mut hits = Vec::new();

    let header_h = 20.0;
    let title = RectF::new(pad, y, content_w * 0.62, header_h);

    let pill_h = 20.0;
    let utc = RectF::new(right - fonts.utc_w, y, fonts.utc_w, pill_h);
    let local = RectF::new(utc.x - 2.0 - fonts.local_w, y, fonts.local_w, pill_h);
    hits.push((Action::ZoneLocal, local));
    hits.push((Action::ZoneUtc, utc));
    y += header_h + 4.0;

    let clock12 = RectF::new(right - fonts.h12_w, y, fonts.h12_w, pill_h);
    let clock24 = RectF::new(clock12.x - 2.0 - fonts.h24_w, y, fonts.h24_w, pill_h);
    hits.push((Action::Clock12, clock12));
    hits.push((Action::Clock24, clock24));
    let update_w = measure_width(&fonts.tiny, &model.update_line) + 16.0;
    let update = RectF::new(clock24.x - 8.0 - update_w, y, update_w, pill_h);
    hits.push((Action::CheckUpdates, update));
    let zone = RectF::new(pad, y, update.x - 8.0 - pad, pill_h);
    y += pill_h + 9.0;

    let dot_y = y + 9.0;
    let badge = RectF::new(pad + 22.0, y, content_w - 22.0, 18.0);
    y += 22.0;
    let count = RectF::new(pad, y, content_w, 38.0);
    y += 38.0 + 2.0;
    let until = RectF::new(pad, y, content_w, 18.0);
    y += 18.0 + 10.0;

    let bar = RectF::new(pad, y, content_w, 9.0);
    y += 9.0 + 4.0;
    let ticks = RectF::new(pad, y, content_w, 14.0);
    y += 14.0 + 12.0;

    let windows_caption = RectF::new(pad, y, content_w, 16.0);
    y += 16.0 + 4.0;
    let mut window_rows = Vec::with_capacity(model.windows.len());
    for _ in 0..model.windows.len() {
        let kind = RectF::new(pad, y, 58.0, 21.0);
        let range = RectF::new(pad + 58.0, y, content_w - 58.0 - 88.0, 21.0);
        let meta = RectF::new(right - 88.0, y, 88.0, 21.0);
        window_rows.push((kind, range, meta));
        y += 21.0;
    }

    y += 8.0;
    let rates_caption = RectF::new(pad, y, content_w * 0.6, 16.0);
    let rates_header = RectF::new(pad + content_w * 0.6, y, content_w * 0.4, 16.0);
    y += 16.0 + 4.0;
    let column_w = 62.0;
    let mut rate_rows = Vec::with_capacity(model.rates.len());
    for _ in 0..model.rates.len() {
        let name = RectF::new(pad, y, content_w - column_w * 3.0, 20.0);
        let mut amounts = [RectF::new(0.0, 0.0, 0.0, 0.0); 3];
        for (i, slot) in amounts.iter_mut().enumerate() {
            let end = right - column_w * (2.0 - i as f64);
            *slot = RectF::new(end - column_w, y, column_w, 20.0);
        }
        rate_rows.push((name, amounts));
        y += 20.0;
    }

    y += 5.0;
    let next_h = measure_wrapped(&fonts.tiny, &model.next_rates, content_w);
    let next_rates = RectF::new(pad, y, content_w, next_h);
    y += next_h + 12.0;

    let separator = RectF::new(0.0, y, card_w, 1.0);
    y += 1.0 + 3.0;

    let row_h = 40.0;
    let switch_w = 40.0;
    let switch_h = 22.0;
    let mut switch_rows = Vec::new();
    for action in [Action::ToggleNotify, Action::ToggleAutostart] {
        let row = RectF::new(8.0, y, card_w - 16.0, row_h);
        let track = RectF::new(
            right - switch_w,
            y + (row_h - switch_h) / 2.0,
            switch_w,
            switch_h,
        );
        hits.push((action, row));
        switch_rows.push((action, row, track));
        y += row_h;
    }

    let footer_h = 34.0;
    let link_row = RectF::new(8.0, y, card_w - 16.0, footer_h);
    let link = RectF::new(pad, y, content_w, footer_h);
    let github_btn = 28.0;
    let github = RectF::new(
        link_row.right() - 4.0 - github_btn,
        y + (footer_h - github_btn) / 2.0,
        github_btn,
        github_btn,
    );
    y += footer_h;
    hits.push((
        Action::OpenPricing,
        RectF::new(
            link_row.x,
            link_row.y,
            github.x - 8.0 - link_row.x,
            footer_h,
        ),
    ));
    hits.push((Action::OpenGithub, github));

    let quit_row = RectF::new(8.0, y, card_w - 16.0, footer_h);
    let quit = RectF::new(pad, y, content_w, footer_h);
    y += footer_h;
    hits.push((Action::Quit, quit_row));

    Plan {
        card_w,
        card_h: y + 10.0,
        radius: 14.0,
        title,
        local,
        utc,
        clock24,
        clock12,
        update,
        zone,
        dot: (pad + 7.5, dot_y),
        badge,
        count,
        until,
        bar,
        ticks,
        windows_caption,
        window_rows,
        rates_caption,
        rates_header,
        rate_rows,
        next_rates,
        separator,
        switch_rows,
        link_row,
        quit_row,
        link,
        github,
        quit,
        hits,
    }
}

fn fill_round(rect: RectF, radius: f64, color: &NSColor) {
    let path = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect.ns(), radius, radius);
    color.setFill();
    path.fill();
}

fn stroke_round(rect: RectF, radius: f64, width: f64, color: &NSColor) {
    let path = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect.ns(), radius, radius);
    path.setLineWidth(width);
    color.setStroke();
    path.stroke();
}

fn fill_circle(cx: f64, cy: f64, radius: f64, color: &NSColor) {
    let rect = RectF::new(cx - radius, cy - radius, radius * 2.0, radius * 2.0);
    let path = NSBezierPath::bezierPathWithOvalInRect(rect.ns());
    color.setFill();
    path.fill();
}

fn fill_rect(rect: RectF, color: &NSColor) {
    color.setFill();
    NSBezierPath::fillRect(rect.ns());
}

fn fill_bar_slice(bar: RectF, radius: f64, x0: f64, x1: f64, color: &NSColor) {
    let x0 = x0.max(bar.x);
    let x1 = x1.min(bar.right());
    if x1 <= x0 {
        return;
    }
    let clip = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(bar.ns(), radius, radius);
    let Some(ctx) = NSGraphicsContext::currentContext() else {
        return;
    };
    ctx.saveGraphicsState();
    clip.addClip();
    fill_rect(RectF::new(x0, bar.y, x1 - x0, bar.h), color);
    ctx.restoreGraphicsState();
}

/// Draw the current model into the current AppKit graphics context.
impl crate::macos::App {
    pub(crate) fn draw_card(&self) {
        let model = &self.model;
        let plan = &self.plan;
        let fonts = &self.fonts;
        let colors = palette(model.dark);
        let Some(ctx) = NSGraphicsContext::currentContext() else {
            return;
        };
        ctx.saveGraphicsState();

        let card = RectF::new(0.0, 0.0, plan.card_w, plan.card_h);
        fill_round(card, plan.radius, &colors.card.color());
        stroke_round(card, plan.radius, 1.0, &colors.border.color());

        // Header pills.
        let draw_pill = |area: RectF, active: bool| -> Retained<NSColor> {
            let (bg, fg) = if active {
                (colors.toggle_active_bg, colors.toggle_active_fg)
            } else {
                (colors.toggle_bg, colors.toggle_fg)
            };
            fill_round(area, 6.0, &bg.color());
            fg.color()
        };
        let local_fg = draw_pill(plan.local, model.zone == Zone::Local);
        let utc_fg = draw_pill(plan.utc, model.zone == Zone::Utc);
        let h24_fg = draw_pill(plan.clock24, !model.twelve_hour);
        let h12_fg = draw_pill(plan.clock12, model.twelve_hour);
        fill_round(plan.update, 6.0, &colors.toggle_bg.color());

        let accent = if model.peak {
            colors.peak.color()
        } else {
            colors.off.color()
        };
        fill_circle(
            plan.dot.0,
            plan.dot.1,
            7.5,
            &accent.colorWithAlphaComponent(0.22),
        );
        fill_circle(plan.dot.0, plan.dot.1, 4.5, &accent);

        // Timeline.
        fill_round(plan.bar, 4.5, &colors.track_bg.color());
        for segment in &model.segments {
            let x0 = plan.bar.x + segment.start as f64 / 1440.0 * plan.bar.w;
            let x1 = plan.bar.x + segment.end as f64 / 1440.0 * plan.bar.w;
            let color = if segment.kind == Kind::Peak {
                colors.peak.color()
            } else {
                colors.off.color()
            };
            fill_bar_slice(plan.bar, 4.5, x0, x1, &color.colorWithAlphaComponent(0.95));
        }
        let now_x = plan.bar.x + (model.now_minute as f64).clamp(0.0, 1440.0) / 1440.0 * plan.bar.w;
        fill_bar_slice(
            plan.bar,
            4.5,
            now_x - 2.0,
            now_x + 2.0,
            &colors.card.color(),
        );
        fill_bar_slice(
            plan.bar,
            4.5,
            now_x - 1.0,
            now_x + 1.0,
            &colors.title.color(),
        );

        // Row highlight behind content.
        if let Some(hover) = model.hover {
            let area = match hover {
                Action::ZoneLocal => Some(plan.local),
                Action::ZoneUtc => Some(plan.utc),
                Action::Clock24 => Some(plan.clock24),
                Action::Clock12 => Some(plan.clock12),
                Action::CheckUpdates => Some(plan.update),
                Action::ToggleNotify | Action::ToggleAutostart => plan
                    .switch_rows
                    .iter()
                    .find(|(action, _, _)| *action == hover)
                    .map(|(_, row, _)| *row),
                Action::OpenPricing => Some(plan.link_row),
                Action::OpenGithub => Some(plan.github),
                Action::Quit => Some(plan.quit_row),
            };
            if let Some(area) = area {
                let pill = matches!(
                    hover,
                    Action::ZoneLocal
                        | Action::ZoneUtc
                        | Action::Clock24
                        | Action::Clock12
                        | Action::CheckUpdates
                        | Action::OpenGithub
                );
                if pill {
                    fill_round(area, 6.0, &colors.row_hover.color());
                } else {
                    fill_round(area.inset(2.0, 2.0), 8.0, &colors.row_hover.color());
                }
            }
        }

        // Switches.
        for (action, _, track) in &plan.switch_rows {
            let on = match action {
                Action::ToggleNotify => model.notify,
                _ => model.autostart,
            };
            let fill = if on {
                colors.switch_on.color()
            } else {
                colors.switch_off.color()
            };
            fill_round(*track, track.h / 2.0, &fill);
            let knob_r = track.h / 2.0 - 2.0;
            let knob_x = if on {
                track.right() - knob_r - 2.0
            } else {
                track.x + knob_r + 2.0
            };
            fill_circle(
                knob_x,
                track.y + track.h / 2.0,
                knob_r,
                &colors.knob.color(),
            );
        }

        fill_rect(plan.separator, &colors.border.color());

        // Text.
        let title_color = colors.title.color();
        let strong_color = colors.strong.color();
        let muted_color = colors.muted.color();
        let faint_color = colors.faint.color();
        let off_color = colors.off.color();
        let peak_color = colors.peak.color();

        draw_text(
            "DeepSeek Price Clock",
            &fonts.title,
            &title_color,
            plan.title,
            Align::Left,
        );
        draw_text("Local", &fonts.pill, &local_fg, plan.local, Align::Center);
        draw_text("UTC", &fonts.pill, &utc_fg, plan.utc, Align::Center);
        draw_text("24h", &fonts.pill, &h24_fg, plan.clock24, Align::Center);
        draw_text("12h", &fonts.pill, &h12_fg, plan.clock12, Align::Center);
        draw_text(
            &model.update_line,
            &fonts.tiny,
            &faint_color,
            plan.update,
            Align::Center,
        );
        draw_text(
            &model.zone_caption,
            &fonts.caption,
            &muted_color,
            plan.zone,
            Align::Left,
        );
        draw_text(
            &model.badge,
            &fonts.badge,
            &strong_color,
            plan.badge,
            Align::Left,
        );
        draw_text(
            &model.countdown,
            &fonts.big,
            &title_color,
            plan.count,
            Align::Left,
        );
        draw_text(
            &model.until,
            &fonts.body,
            &muted_color,
            plan.until,
            Align::Left,
        );

        let ticks = if model.twelve_hour {
            ["12a", "6a", "12p", "6p", "12a"]
        } else {
            ["00", "06", "12", "18", "24"]
        };
        for (i, label) in ticks.iter().enumerate() {
            let fraction = i as f64 / 4.0;
            let center = plan.ticks.x + fraction * plan.ticks.w;
            let area = match i {
                0 => RectF::new(plan.ticks.x, plan.ticks.y, 60.0, 14.0),
                4 => RectF::new(plan.ticks.right() - 60.0, plan.ticks.y, 60.0, 14.0),
                _ => RectF::new(center - 30.0, plan.ticks.y, 60.0, 14.0),
            };
            let align = match i {
                0 => Align::Left,
                4 => Align::Right,
                _ => Align::Center,
            };
            draw_text(label, &fonts.tiny, &faint_color, area, align);
        }

        draw_text(
            &model.windows_caption,
            &fonts.caption,
            &muted_color,
            plan.windows_caption,
            Align::Left,
        );
        for (i, window) in model.windows.iter().enumerate() {
            if i >= plan.window_rows.len() {
                break;
            }
            let (kind, range, meta) = plan.window_rows[i];
            let kind_color = if window.kind == Kind::Peak {
                &peak_color
            } else {
                &off_color
            };
            let font = if window.current {
                &fonts.strong
            } else {
                &fonts.body
            };
            let meta_font = if window.current {
                &fonts.strong
            } else {
                &fonts.caption
            };
            let label = if window.kind == Kind::Peak {
                "Peak"
            } else {
                "Off-peak"
            };
            draw_text(label, font, kind_color, kind, Align::Left);
            draw_text(&window.range, font, &strong_color, range, Align::Left);
            draw_text(&window.meta, meta_font, &faint_color, meta, Align::Right);
        }

        draw_text(
            &model.rates_caption,
            &fonts.caption,
            &muted_color,
            plan.rates_caption,
            Align::Left,
        );
        draw_text(
            &model.rates_header,
            &fonts.caption,
            &muted_color,
            plan.rates_header,
            Align::Right,
        );
        for (i, rate) in model.rates.iter().enumerate() {
            if i >= plan.rate_rows.len() {
                break;
            }
            let (name, amounts) = &plan.rate_rows[i];
            draw_text(&rate.name, &fonts.body, &strong_color, *name, Align::Left);
            for (slot, amount) in amounts.iter().zip(rate.amounts.iter()) {
                draw_text(amount, &fonts.body, &strong_color, *slot, Align::Right);
            }
        }
        draw_wrapped(
            &model.next_rates,
            &fonts.tiny,
            &faint_color,
            plan.next_rates,
        );

        for (action, row, _) in &plan.switch_rows {
            let label = match action {
                Action::ToggleNotify => "Notify me when prices switch",
                _ => "Start at login",
            };
            let area = RectF::new(plan.link.x, row.y, plan.link.w - 52.0, row.h);
            draw_text(label, &fonts.body, &strong_color, area, Align::Left);
        }
        draw_text(
            "Open pricing page \u{2192}",
            &fonts.body,
            &strong_color,
            plan.link,
            Align::Left,
        );
        if let Some(image) = if model.dark {
            self.github_dark.as_ref()
        } else {
            self.github_light.as_ref()
        } {
            let side = 16.0;
            let rect = RectF::new(
                plan.github.x + (plan.github.w - side) / 2.0,
                plan.github.y + (plan.github.h - side) / 2.0,
                side,
                side,
            );
            image.drawInRect(rect.ns());
        }
        draw_text("Quit", &fonts.body, &strong_color, plan.quit, Align::Left);

        ctx.restoreGraphicsState();
    }
}

/// Load one of the generated 32 px GitHub PNGs into an NSImage.
pub fn load_image(bytes: &[u8]) -> Option<Retained<NSImage>> {
    let data = NSData::from_vec(bytes.to_vec());
    NSImage::initWithData(NSImage::alloc(), &data)
}

pub(crate) struct CardViewIvars {
    tracking: RefCell<Option<Retained<NSTrackingArea>>>,
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "DeepSeekCardView"]
    #[ivars = CardViewIvars]
    pub(crate) struct CardView;

    unsafe impl NSObjectProtocol for CardView {}

    impl CardView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty_rect: NSRect) {
            with_app(|app| app.draw_card());
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            let point = self.convertPoint_fromView(event.locationInWindow(), None);
            crate::macos::card_mouse_down(point.x, point.y);
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, event: &NSEvent) {
            let point = self.convertPoint_fromView(event.locationInWindow(), None);
            crate::macos::card_mouse_moved(point.x, point.y);
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            crate::macos::card_mouse_exit();
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            if event.keyCode() == 53 {
                crate::macos::card_escape();
            }
        }

        #[unsafe(method(updateTrackingAreas))]
        fn update_tracking_areas(&self) {
            if let Some(old) = self.ivars().tracking.borrow_mut().take() {
                self.removeTrackingArea(&old);
            }
            let options = NSTrackingAreaOptions::MouseEnteredAndExited
                | NSTrackingAreaOptions::MouseMoved
                | NSTrackingAreaOptions::ActiveAlways
                | NSTrackingAreaOptions::InVisibleRect;
            let area = unsafe {
                NSTrackingArea::initWithRect_options_owner_userInfo(
                    NSTrackingArea::alloc(),
                    NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0)),
                    options,
                    Some(obj_ref(self)),
                    None,
                )
            };
            self.addTrackingArea(&area);
            *self.ivars().tracking.borrow_mut() = Some(area);
        }
    }
);

impl CardView {
    pub(crate) fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Self> {
        let view = Self::alloc(mtm).set_ivars(CardViewIvars {
            tracking: RefCell::new(None),
        });
        unsafe { msg_send![super(view), initWithFrame: frame] }
    }
}
