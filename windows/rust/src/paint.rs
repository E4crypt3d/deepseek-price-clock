//! The GNOME-style popup card for the Windows clock.
//!
//! Windows has no supported way to put a live widget in the taskbar, so the
//! tray icon opens this: a rounded panel that mirrors the GNOME Shell menu —
//! status dot, big countdown, 24-hour timeline, upcoming windows and the rate
//! table. It is drawn by hand into a 32-bit DIB (so it can be blitted as a
//! layered window with a soft shadow and real rounded corners) instead of
//! using a Win32 menu, which is what made the old Windows build look nothing
//! like the extension.
//!
//! Shapes are rasterised here with 4x4 supersampling; text is GDI (Segoe UI)
//! because that is the one text renderer every Windows machine already has.
//! The card follows the Windows light/dark app theme, as the extension follows
//! the shell's.

use std::mem::size_of;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{HWND, RECT, SIZE};
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject, DrawTextW, GetDC,
    GetStockObject, GetTextExtentPoint32W, ReleaseDC, SelectObject, SetBkMode, SetTextColor,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
    DEFAULT_GUI_FONT, DEFAULT_PITCH, DIB_RGB_COLORS, DT_CALCRECT, DT_CENTER, DT_LEFT, DT_NOPREFIX,
    DT_RIGHT, DT_SINGLELINE, DT_TOP, DT_VCENTER, DT_WORDBREAK, FF_DONTCARE, FW_BOLD, FW_NORMAL,
    FW_SEMIBOLD, HBITMAP, HDC, HFONT, HGDIOBJ, OUT_TT_PRECIS, RGBQUAD, TRANSPARENT,
};

use deepseek_price_clock::pricing::{Kind, Segment};

/// Clicks the card understands. Anything else is not interactive.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    ZoneLocal,
    ZoneUtc,
    ToggleNotify,
    ToggleAutostart,
    /// The 24h / 12h pills in the header, like the GNOME menu's.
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

/// Everything the card shows, already formatted by the caller so this module
/// only has to worry about layout and paint.
pub struct Model {
    pub peak: bool,
    pub zone: Zone,
    pub dark: bool,
    pub zone_caption: String,
    pub badge: String,
    pub countdown: String,
    pub until: String,
    pub segments: Vec<Segment>,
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
    /// 12-hour times instead of 24-hour.
    pub twelve_hour: bool,
    /// Tiny header line: current version and the check/update status.
    pub update_line: String,
    pub hover: Option<Action>,
}

/// A reusable drawing surface: one memory DC, one DIB section and one set of
/// fonts, kept alive across repaints.
///
/// The card is redrawn every second while it is open, so allocating a fresh
/// DIB and a new font family per frame would churn the GDI heap a thousand
/// times an hour. Instead the card is always laid out at the same size for a
/// given DPI scale, so the surface is built once and reused; a scale change
/// (moving to another monitor) rebuilds it.
pub struct Surface {
    hdc: HDC,
    bitmap: HBITMAP,
    bits: *mut u8,
    fonts: Fonts,
    width: i32,
    height: i32,
    scale: f32,
    /// Where the card is inside the bitmap, and how much of each rim pixel it
    /// covers. Kept here rather than allocated per frame: at 125 % scaling this
    /// is ~630 KB, and the card repaints every second while it is open.
    mask: Vec<u8>,
    /// The bitmap the DC had selected before ours; restored on teardown.
    previous: HGDIOBJ,
}

impl Surface {
    /// Ensure the surface holds a bitmap of `width` x `height`, reusing the
    /// existing one when the size already matches. Returns false only if the
    /// GDI objects could not be created.
    pub fn fit(&mut self, width: i32, height: i32) -> bool {
        if !self.hdc.is_null() && self.width == width && self.height == height {
            return true;
        }
        // Keep the fonts: they belong to the scale, not the size.
        self.release_bitmap();
        unsafe {
            let screen = GetDC(null_mut() as HWND);
            if screen.is_null() {
                return false;
            }
            let header = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height, // top-down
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
            let mut bits: *mut core::ffi::c_void = null_mut();
            let bitmap = CreateDIBSection(screen, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bitmap.is_null() || bits.is_null() {
                if !bitmap.is_null() {
                    DeleteObject(bitmap as HGDIOBJ);
                }
                ReleaseDC(null_mut() as HWND, screen);
                return false;
            }
            let hdc = CreateCompatibleDC(screen);
            ReleaseDC(null_mut() as HWND, screen);
            if hdc.is_null() {
                DeleteObject(bitmap as HGDIOBJ);
                return false;
            }

            self.previous = SelectObject(hdc, bitmap as HGDIOBJ);
            configure_text(hdc);
            self.hdc = hdc;
            self.bitmap = bitmap;
            self.bits = bits as *mut u8;
            self.width = width;
            self.height = height;
            self.mask = vec![0u8; (width * height) as usize];
            true
        }
    }

    /// Free just the DC and bitmap, keeping the fonts (a resize without a DPI
    /// change must not rebuild them).
    fn release_bitmap(&mut self) {
        unsafe {
            if !self.hdc.is_null() {
                // Deselect ours first: `DeleteObject` silently fails on a
                // handle still selected into a DC, which is exactly how this
                // kind of code leaks without anyone noticing.
                SelectObject(self.hdc, GetStockObject(DEFAULT_GUI_FONT) as HGDIOBJ);
                if !self.previous.is_null() {
                    SelectObject(self.hdc, self.previous);
                }
                DeleteDC(self.hdc);
                self.hdc = null_mut();
            }
            if !self.bitmap.is_null() {
                DeleteObject(self.bitmap as HGDIOBJ);
                self.bitmap = null_mut();
            }
            self.bits = null_mut();
            self.width = 0;
            self.height = 0;
            self.mask = Vec::new();
            self.previous = null_mut();
        }
    }

    /// Free everything: the bitmap and the fonts. Safe to call more than once.
    fn release(&mut self) {
        self.release_bitmap();
        self.fonts.destroy();
    }
}

impl Default for Surface {
    fn default() -> Self {
        Surface {
            hdc: null_mut(),
            bitmap: null_mut(),
            bits: null_mut(),
            fonts: Fonts {
                big: null_mut(),
                title: null_mut(),
                badge: null_mut(),
                body: null_mut(),
                strong: null_mut(),
                caption: null_mut(),
                tiny: null_mut(),
                pill: null_mut(),
            },
            width: 0,
            height: 0,
            scale: 1.0,
            mask: Vec::new(),
            previous: null_mut(),
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        self.release();
    }
}

/// A rendered card: a memory DC holding a premultiplied BGRA bitmap ready for
/// `UpdateLayeredWindow`, plus the click areas in bitmap coordinates.
pub struct Card {
    pub hdc: HDC,
    pub bits: *mut u8,
    pub width: i32,
    pub height: i32,
    /// Size of the visible card, i.e. the bitmap minus its shadow margin.
    pub card_w: i32,
    pub card_h: i32,
    /// Where the visible card starts inside the bitmap (the rest is shadow).
    pub offset_x: i32,
    pub offset_y: i32,
    pub hits: Vec<(Action, RECT)>,
}

impl Card {
    /// Write the rendered bitmap as a 32-bit BMP. Used by `--preview`, which is
    /// how the README screenshots and the layout are checked without Windows.
    pub fn save_bmp(&self, path: &str) -> bool {
        use std::io::Write;
        let stride = (self.width * 4) as usize;
        let image = stride * self.height as usize;
        let mut header = Vec::with_capacity(54);
        let file_size = 54 + image;
        header.extend_from_slice(b"BM");
        header.extend_from_slice(&(file_size as u32).to_le_bytes());
        header.extend_from_slice(&[0, 0, 0, 0]);
        header.extend_from_slice(&54u32.to_le_bytes());
        header.extend_from_slice(&40u32.to_le_bytes());
        header.extend_from_slice(&self.width.to_le_bytes());
        header.extend_from_slice(&(-self.height).to_le_bytes());
        header.extend_from_slice(&1u16.to_le_bytes());
        header.extend_from_slice(&32u16.to_le_bytes());
        header.extend_from_slice(&0u32.to_le_bytes());
        header.extend_from_slice(&(image as u32).to_le_bytes());
        header.extend_from_slice(&[0u8; 16]);
        let Ok(mut file) = std::fs::File::create(path) else {
            return false;
        };
        let pixels = unsafe { std::slice::from_raw_parts(self.bits, image) };
        file.write_all(&header).is_ok() && file.write_all(pixels).is_ok()
    }

    // The card borrows its pixels from the Surface now, so there is nothing to
    // free here: dropping the Surface releases the DC, the DIB and the fonts.
}

#[derive(Clone, Copy)]
struct Rgb(u8, u8, u8);

#[derive(Clone, Copy)]
struct Ink {
    rgb: Rgb,
    alpha: f32,
}

const fn ink(r: u8, g: u8, b: u8) -> Ink {
    Ink {
        rgb: Rgb(r, g, b),
        alpha: 1.0,
    }
}

impl Ink {
    fn alpha(self, alpha: f32) -> Ink {
        Ink { alpha, ..self }
    }
}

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
    shade: Ink,
    shadow_alpha: f32,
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
            shade: ink(0, 0, 0),
            shadow_alpha: 0.46,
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
            shade: ink(0, 0, 0),
            shadow_alpha: 0.24,
        }
    }
}

// The GitHub mark (assets/github_logo.svg), rasterised once into coverage
// masks by windows/tools/make-icons.py and embedded: one frame per icon size
// the card can ask for at a whole-number DPI scale. Picked, never scaled, so
// drawing it is a 1:1 blit. 4.5 KB total — less than the whale tray masks this
// build used to carry.
const GITHUB_MASKS: &[(i32, &[u8])] = &[
    (16, include_bytes!("../assets/github-16.mask")),
    (20, include_bytes!("../assets/github-20.mask")),
    (24, include_bytes!("../assets/github-24.mask")),
    (32, include_bytes!("../assets/github-32.mask")),
    (48, include_bytes!("../assets/github-48.mask")),
];

/// The frame closest to `want`. A tie prefers the smaller frame, which keeps
/// the mark from touching the row's edges when the DPI lands between sizes.
fn github_mask(want: i32) -> (i32, &'static [u8]) {
    let mut best = GITHUB_MASKS[0];
    for frame in GITHUB_MASKS {
        if (frame.0 - want).abs() < (best.0 - want).abs() {
            best = *frame;
        }
    }
    best
}

// --------------------------------------------------------------------------
// Canvas

#[derive(Clone, Copy)]
struct RectF {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl RectF {
    fn right(&self) -> f32 {
        self.x + self.w
    }

    fn bottom(&self) -> f32 {
        self.y + self.h
    }
}

/// Signed distance from a point to a rounded rectangle: negative inside.
#[inline]
fn round_rect_distance(px: f32, py: f32, rect: RectF, radius: f32) -> f32 {
    let half_w = rect.w / 2.0;
    let half_h = rect.h / 2.0;
    let r = radius.min(half_w).min(half_h).max(0.0);
    let qx = (px - (rect.x + half_w)).abs() - (half_w - r);
    let qy = (py - (rect.y + half_h)).abs() - (half_h - r);
    // Most pixels are well inside the shape; skip the sqrt there (the result
    // is exactly zero, as before).
    let outside = if qx <= 0.0 && qy <= 0.0 {
        0.0
    } else {
        (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt()
    };
    outside + qx.max(qy).min(0.0) - r
}

/// Four by four sample offsets, the same pattern for every shape so edges are
/// smooth at any size and DPI.
const SAMPLES: f32 = 4.0;

/// Coverage of a rounded rectangle, 4x4 supersampled at the edges.
///
/// The 16-sample loop is the expensive part, and it is only ever needed within
/// one pixel of the edge. The distance field is 1-Lipschitz and the samples sit
/// at most 0.53 from the pixel centre, so a centre distance beyond 0.75 proves
/// every sample agrees: fully inside or fully outside. Testing that once first
/// skips the loop for the overwhelming majority of a card's pixels, which is
/// what made a single repaint cost ~175 ms.
#[inline]
fn rounded_coverage(px: f32, py: f32, rect: RectF, radius: f32) -> f32 {
    let centre = round_rect_distance(px + 0.5, py + 0.5, rect, radius);
    if centre <= -0.75 {
        return 1.0;
    }
    if centre >= 0.75 {
        return 0.0;
    }
    let mut covered = 0.0;
    for sy in 0..4 {
        for sx in 0..4 {
            let ox = (sx as f32 + 0.5) / SAMPLES;
            let oy = (sy as f32 + 0.5) / SAMPLES;
            if round_rect_distance(px + ox, py + oy, rect, radius) <= 0.0 {
                covered += 1.0;
            }
        }
    }
    covered / (SAMPLES * SAMPLES)
}

struct Canvas {
    w: i32,
    h: i32,
    /// Card-local drawing coordinates are shifted by the shadow margin.
    ox: i32,
    oy: i32,
    bits: *mut u8,
}

impl Canvas {
    unsafe fn new(w: i32, h: i32, ox: i32, oy: i32, bits: *mut u8) -> Canvas {
        let canvas = Canvas { w, h, ox, oy, bits };
        std::ptr::write_bytes(bits, 0, (w * h * 4) as usize);
        canvas
    }

    /// Source-over composite in straight (not premultiplied) alpha. The final
    /// pass premultiplies once for `UpdateLayeredWindow`.
    ///
    /// This runs once per pixel per layer — several hundred thousand times a
    /// frame — so the per-channel divide is hoisted to a single reciprocal and
    /// the `round`/`clamp` pair is replaced by `+ 0.5` plus a saturating cast.
    /// The result is the same value; the arithmetic is just cheaper.
    #[inline]
    fn blend(&mut self, x: i32, y: i32, color: Ink) {
        let (x, y) = (x + self.ox, y + self.oy);
        if x < 0 || y < 0 || x >= self.w || y >= self.h || color.alpha <= 0.0 {
            return;
        }
        let i = ((y * self.w + x) * 4) as usize;
        let sa = color.alpha.clamp(0.0, 1.0);
        unsafe {
            let dst = self.bits.add(i);
            // The card body, opaque shadow cutout and solid fills all arrive
            // with alpha 1; source-over then reduces to a plain store. Skipping
            // the divide/floats here is a large win over a full card repaint.
            if sa >= 1.0 {
                *dst.add(0) = color.rgb.2;
                *dst.add(1) = color.rgb.1;
                *dst.add(2) = color.rgb.0;
                *dst.add(3) = 255;
                return;
            }
            let da = *dst.add(3) as f32 * (1.0 / 255.0);
            let oa = sa + da * (1.0 - sa);
            if oa <= 0.0 {
                return;
            }
            let inv = 1.0 / oa;
            let src_weight = sa * inv;
            let dst_weight = da * (1.0 - sa) * inv;
            let src = [color.rgb.2 as f32, color.rgb.1 as f32, color.rgb.0 as f32]; // BGR
            for (c, channel) in src.iter().enumerate() {
                let v = channel * src_weight + *dst.add(c) as f32 * dst_weight;
                *dst.add(c) = (v + 0.5) as u8;
            }
            *dst.add(3) = (oa * 255.0 + 0.5) as u8;
        }
    }

    /// Composite an 8-bit coverage mask, tinted with `color`, 1:1 at (x, y).
    ///
    /// The frame is already at the card's device pixel size, so there is no
    /// scaling and no allocation — a straight source-over pass over the
    /// covered pixels only, skipped entirely where the mask is empty.
    fn blit_mask(&mut self, alpha: &[u8], size: i32, x: f32, y: f32, color: Ink) {
        let (xi, yi) = (x.floor() as i32, y.floor() as i32);
        for row in 0..size {
            for col in 0..size {
                let a = alpha[(row * size + col) as usize];
                if a == 0 {
                    continue;
                }
                let coverage = a as f32 * (1.0 / 255.0);
                self.blend(xi + col, yi + row, color.alpha(color.alpha * coverage));
            }
        }
    }

    fn fill_rect(&mut self, rect: RectF, color: Ink) {
        let (x0, y0) = (rect.x.floor() as i32, rect.y.floor() as i32);
        let (x1, y1) = (rect.right().ceil() as i32, rect.bottom().ceil() as i32);
        for y in y0..y1 {
            for x in x0..x1 {
                self.blend(x, y, color);
            }
        }
    }

    fn fill_round_rect(&mut self, rect: RectF, radius: f32, color: Ink) {
        let (x0, y0) = (rect.x.floor() as i32, rect.y.floor() as i32);
        let (x1, y1) = (rect.right().ceil() as i32, rect.bottom().ceil() as i32);
        for y in y0..y1 {
            for x in x0..x1 {
                let coverage = rounded_coverage(x as f32, y as f32, rect, radius);
                if coverage > 0.0 {
                    self.blend(x, y, color.alpha(color.alpha * coverage));
                }
            }
        }
    }

    /// The 1 px hairline around the card, sampled from the same distance field
    /// so it follows the corners cleanly.
    fn stroke_round_rect(&mut self, rect: RectF, radius: f32, width: f32, color: Ink) {
        let (x0, y0) = (rect.x.floor() as i32, rect.y.floor() as i32);
        let (x1, y1) = (rect.right().ceil() as i32, rect.bottom().ceil() as i32);
        for y in y0..y1 {
            for x in x0..x1 {
                // Only the band within `width` of the edge can be painted. One
                // distance test rejects the rest, which is nearly every pixel of
                // the card — the same trick as `rounded_coverage`.
                let centre = round_rect_distance(x as f32 + 0.5, y as f32 + 0.5, rect, radius);
                if centre > 0.75 || centre < -(width + 0.75) {
                    continue;
                }
                let mut inside: f32 = 0.0;
                let mut band: f32 = 0.0;
                for sy in 0..4 {
                    for sx in 0..4 {
                        let ox = (sx as f32 + 0.5) / SAMPLES;
                        let oy = (sy as f32 + 0.5) / SAMPLES;
                        let d = round_rect_distance(x as f32 + ox, y as f32 + oy, rect, radius);
                        if d <= 0.0 {
                            inside += 1.0;
                        }
                        if d > -width && d <= 0.0 {
                            band += 1.0;
                        }
                    }
                }
                if band > 0.0 {
                    // Clip the stroke to the pixels the shape covers, so the
                    // outside of the card keeps its shadow-only alpha.
                    let coverage = (band / 16.0).min(inside / 16.0);
                    self.blend(x, y, color.alpha(color.alpha * coverage));
                }
            }
        }
    }

    fn fill_circle(&mut self, cx: f32, cy: f32, radius: f32, color: Ink) {
        let rect = RectF {
            x: cx - radius,
            y: cy - radius,
            w: radius * 2.0,
            h: radius * 2.0,
        };
        self.fill_round_rect(rect, radius, color);
    }

    /// Fill a horizontal slice of a rounded bar, clipped to the bar's corners.
    /// Used for the timeline bands and its "now" marker.
    fn fill_bar_slice(&mut self, bar: RectF, radius: f32, x0: f32, x1: f32, color: Ink) {
        let x0 = x0.max(bar.x).floor() as i32;
        let x1 = x1.min(bar.right()).ceil() as i32;
        for y in bar.y.floor() as i32..bar.bottom().ceil() as i32 {
            for x in x0..x1 {
                let coverage = rounded_coverage(x as f32, y as f32, bar, radius);
                if coverage > 0.0 {
                    self.blend(x, y, color.alpha(color.alpha * coverage));
                }
            }
        }
    }

    /// Soft drop shadow: alpha falls off with the distance from a rounded
    /// rectangle, so the card floats instead of sitting in a hard-edged box.
    /// The opaque card body is cut out: the card is painted over it next, so
    /// blending shadow pixels there can never change a pixel and was most of
    /// the shadow cost.
    fn shadow(
        &mut self,
        rect: RectF,
        radius: f32,
        blur: f32,
        color: Ink,
        strength: f32,
        cutout: RectF,
        cutout_radius: f32,
    ) {
        let x0 = (rect.x - blur).floor() as i32;
        let y0 = (rect.y - blur).floor() as i32;
        let x1 = (rect.right() + blur).ceil() as i32;
        let y1 = (rect.bottom() + blur).ceil() as i32;
        // Any pixel centre inside this inset rectangle is strictly inside the
        // opaque card (its distance is at most -radius), so it can be skipped
        // with two comparisons and no distance math at all.
        let inner_x0 = cutout.x + cutout_radius;
        let inner_x1 = cutout.right() - cutout_radius;
        let inner_y0 = cutout.y + cutout_radius;
        let inner_y1 = cutout.bottom() - cutout_radius;
        for y in y0..y1 {
            let fy = y as f32 + 0.5;
            for x in x0..x1 {
                let fx = x as f32 + 0.5;
                if fx >= inner_x0 && fx <= inner_x1 && fy >= inner_y0 && fy <= inner_y1 {
                    continue;
                }
                if fx >= cutout.x
                    && fx <= cutout.right()
                    && fy >= cutout.y
                    && fy <= cutout.bottom()
                    && round_rect_distance(fx, fy, cutout, cutout_radius) <= -0.75
                {
                    continue;
                }
                let d = round_rect_distance(fx, fy, rect, radius);
                if d > blur {
                    continue;
                }
                let t = ((blur - d) / blur).clamp(0.0, 1.0);
                let alpha = strength * t * t;
                if alpha > 0.002 {
                    self.blend(x, y, color.alpha(alpha));
                }
            }
        }
    }

    /// Force the card's interior fully opaque, then premultiply everything for
    /// the layered window.
    ///
    /// The interior has to become opaque because GDI paints glyphs straight
    /// into the colour bytes and never touches the alpha channel, so the text
    /// would otherwise sit on whatever alpha the background left behind. But
    /// the card is drawn *anti-aliased*, and the pixels GDI uses to smooth a
    /// glyph edge are already composited into the colour bytes by the time we
    /// get here: they are the right shade of grey, and their coverage is baked
    /// in. The mask must therefore not be used to overwrite alpha in the
    /// interior — doing that turns every smoothed edge pixel into a fully
    /// opaque hard pixel and the text reads as jagged. Only the card's
    /// outside (the shadow, the rounded corners) keeps the mask's soft alpha;
    /// its colour is already straight, so it just gets premultiplied.
    fn seal(&mut self, mask: &[u8]) {
        for (i, &outside) in mask.iter().enumerate() {
            unsafe {
                let p = self.bits.add(i * 4);
                if outside == 0 {
                    // Outside the card: shadow only.
                    let a = *p.add(3);
                    if a != 255 {
                        for c in 0..3 {
                            *p.add(c) = ((*p.add(c) as u32 * a as u32 + 127) / 255) as u8;
                        }
                    }
                } else if outside < 255 {
                    // The anti-aliased rim of the rounded corners: blend the
                    // mask coverage in, so the card's own edge stays smooth
                    // against the desktop instead of being cut off square.
                    let a = outside;
                    *p.add(3) = a;
                    if a != 255 {
                        for c in 0..3 {
                            *p.add(c) = ((*p.add(c) as u32 * a as u32 + 127) / 255) as u8;
                        }
                    }
                } else {
                    // Inside the card: already opaque and already straight-
                    // alpha, which is exactly what alpha 255 wants — leave the
                    // colour bytes alone so glyph smoothing survives intact.
                    if *p.add(3) != 255 {
                        *p.add(3) = 255;
                    }
                }
            }
        }
    }
}

// --------------------------------------------------------------------------
// Text

struct Fonts {
    big: HFONT,
    title: HFONT,
    badge: HFONT,
    body: HFONT,
    strong: HFONT,
    caption: HFONT,
    tiny: HFONT,
    pill: HFONT,
}

/// A named font at a logical size, in device pixels once `scale` is applied.
///
/// Two things matter for legible text here. The height is `?height` (character
/// height) and is never rounded: a 13.5 px font asked for as 14 px is a
/// different font than the one the layout was designed around, and at 125 %
/// scaling every size would land on the wrong pixel grid. And the quality is
/// ClearType, not `ANTIALIASED_QUALITY` — the latter is GDI's old mode, which
/// drops the subpixel rendering every other Windows surface uses.
fn make_font(size: f32, weight: u32) -> HFONT {
    let name: Vec<u16> = "Segoe UI\0".encode_utf16().collect();
    unsafe {
        CreateFontW(
            -(size.max(1.0).round() as i32),
            0,
            0,
            0,
            weight as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_TT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            CLEARTYPE_QUALITY as u32,
            (DEFAULT_PITCH | FF_DONTCARE) as u32,
            name.as_ptr(),
        )
    }
}

impl Fonts {
    fn new(scale: f32) -> Fonts {
        Fonts {
            big: make_font(30.0 * scale, FW_BOLD),
            title: make_font(15.0 * scale, FW_BOLD),
            badge: make_font(13.5 * scale, FW_SEMIBOLD),
            body: make_font(13.0 * scale, FW_NORMAL),
            strong: make_font(13.0 * scale, FW_SEMIBOLD),
            caption: make_font(12.0 * scale, FW_NORMAL),
            tiny: make_font(11.0 * scale, FW_NORMAL),
            pill: make_font(11.5 * scale, FW_NORMAL),
        }
    }

    fn destroy(&self) {
        unsafe {
            for font in [
                self.big,
                self.title,
                self.badge,
                self.body,
                self.strong,
                self.caption,
                self.tiny,
                self.pill,
            ] {
                DeleteObject(font as HGDIOBJ);
            }
        }
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Set up the card's DC for high-quality glyph rendering.
///
/// ClearType is requested per font (see [`make_font`]) and is honoured by GDI
/// on a memory DC as long as the system has ClearType on. What the DC still
/// needs is `TRANSPARENT` background mode: the card behind the text is not one
/// flat colour (the hero sits on the panel, the ticks sit on the timeline), so
/// an opaque glyph cell would punch grey boxes through it.
fn configure_text(dc: HDC) {
    unsafe {
        SetBkMode(dc, TRANSPARENT as i32);
    }
}

fn colorref(rgb: Rgb) -> u32 {
    rgb.0 as u32 | (rgb.1 as u32) << 8 | (rgb.2 as u32) << 16
}

unsafe fn text_width(dc: HDC, font: HFONT, text: &str) -> i32 {
    SelectObject(dc, font as HGDIOBJ);
    let text = wide(text);
    let mut size = SIZE { cx: 0, cy: 0 };
    GetTextExtentPoint32W(dc, text.as_ptr(), text.len() as i32 - 1, &mut size);
    size.cx
}

unsafe fn draw_text(dc: HDC, font: HFONT, color: Ink, text: &str, rect: RECT, align: u32) {
    SelectObject(dc, font as HGDIOBJ);
    SetTextColor(dc, colorref(color.rgb));
    let text = wide(text);
    let mut rect = rect;
    DrawTextW(
        dc,
        text.as_ptr(),
        -1,
        &mut rect,
        align | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
}

unsafe fn measure_wrapped(dc: HDC, font: HFONT, text: &str, width: i32) -> i32 {
    SelectObject(dc, font as HGDIOBJ);
    let text = wide(text);
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: width,
        bottom: 0,
    };
    DrawTextW(
        dc,
        text.as_ptr(),
        -1,
        &mut rect,
        DT_CALCRECT | DT_WORDBREAK | DT_LEFT | DT_NOPREFIX,
    );
    rect.bottom - rect.top
}

unsafe fn draw_wrapped(dc: HDC, font: HFONT, color: Ink, text: &str, rect: RECT) {
    SelectObject(dc, font as HGDIOBJ);
    SetTextColor(dc, colorref(color.rgb));
    let text = wide(text);
    let mut rect = rect;
    DrawTextW(
        dc,
        text.as_ptr(),
        -1,
        &mut rect,
        DT_WORDBREAK | DT_LEFT | DT_TOP | DT_NOPREFIX,
    );
}

// --------------------------------------------------------------------------
// Layout

fn rect(x: f32, y: f32, w: f32, h: f32) -> RECT {
    RECT {
        left: x.round() as i32,
        top: y.round() as i32,
        right: (x + w).round() as i32,
        bottom: (y + h).round() as i32,
    }
}

struct Plan {
    card_w: f32,
    card_h: f32,
    title: RECT,
    local: RECT,
    utc: RECT,
    clock24: RECT,
    clock12: RECT,
    /// Tiny version/update pill between the zone caption and the format pills.
    update: RECT,
    zone: RECT,
    dot: (f32, f32),
    badge: RECT,
    count: RECT,
    until: RECT,
    bar: RectF,
    ticks: RECT,
    windows_caption: RECT,
    window_rows: Vec<(RECT, RECT, RECT)>,
    rates_caption: RECT,
    rates_header: RECT,
    rate_rows: Vec<(RECT, [RECT; 3])>,
    next_rates: RECT,
    separator: RECT,
    switch_rows: Vec<(Action, RECT, RECT)>,
    link_row: RECT,
    quit_row: RECT,
    link: RECT,
    /// Small octocat button at the right end of the pricing row.
    github: RECT,
    quit: RECT,
    hits: Vec<(Action, RECT)>,
    radius: f32,
}

fn plan(model: &Model, scale: f32, dc: HDC, fonts: &Fonts) -> Plan {
    let s = |v: f32| v * scale;
    let pad = s(18.0);
    let card_w = s(400.0);
    let content_w = card_w - pad * 2.0;
    let right = card_w - pad;
    let mut y = s(16.0);
    let mut hits = Vec::new();

    // Header: title on the left, Local/UTC pills on the right.
    let header_h = s(20.0);
    let title = rect(pad, y, content_w * 0.62, header_h);

    let pill_h = s(20.0);
    let pill_pad = s(9.0);
    let local_text = unsafe { text_width(dc, fonts.pill, "Local") } as f32;
    let utc_text = unsafe { text_width(dc, fonts.pill, "UTC") } as f32;
    let local_w = local_text + pill_pad * 2.0;
    let utc_w = utc_text + pill_pad * 2.0;
    let utc = rect(right - utc_w, y, utc_w, pill_h);
    let local = rect(right - utc_w - s(2.0) - local_w, y, local_w, pill_h);
    hits.push((Action::ZoneLocal, local));
    hits.push((Action::ZoneUtc, utc));
    y += header_h + s(4.0);

    // Second header row: the zone caption on the left and the 24h/12h pills
    // on the right, the same pair the GNOME menu shows. A settings row for a
    // two-option choice was more card than the choice deserved.
    let h24_text = unsafe { text_width(dc, fonts.pill, "24h") } as f32;
    let h12_text = unsafe { text_width(dc, fonts.pill, "12h") } as f32;
    let h24_w = h24_text + pill_pad * 2.0;
    let h12_w = h12_text + pill_pad * 2.0;
    let clock12 = rect(right - h12_w, y, h12_w, pill_h);
    let clock24 = rect(right - h12_w - s(2.0) - h24_w, y, h24_w, pill_h);
    hits.push((Action::Clock12, clock12));
    hits.push((Action::Clock24, clock24));
    let update_text = unsafe { text_width(dc, fonts.tiny, &model.update_line) } as f32;
    let update_w = update_text + s(12.0);
    let update = rect(clock24.left as f32 - s(8.0) - update_w, y, update_w, pill_h);
    let zone = rect(pad, y, update.left as f32 - s(8.0) - pad, pill_h);
    hits.push((Action::CheckUpdates, update));
    y += pill_h + s(9.0);

    // Hero: status dot, badge, the countdown and when the next flip is.
    let dot_y = y + s(9.0);
    let badge = rect(pad + s(22.0), y, content_w - s(22.0), s(18.0));
    y += s(22.0);
    let count = rect(pad, y, content_w, s(38.0));
    y += s(38.0) + s(2.0);
    let until = rect(pad, y, content_w, s(18.0));
    y += s(18.0) + s(10.0);

    let bar = RectF {
        x: pad,
        y,
        w: content_w,
        h: s(9.0),
    };
    y += s(9.0) + s(4.0);
    let ticks = rect(pad, y, content_w, s(14.0));
    y += s(14.0) + s(12.0);

    let windows_caption = rect(pad, y, content_w, s(16.0));
    y += s(16.0) + s(4.0);
    let mut window_rows = Vec::new();
    for _ in 0..model.windows.len() {
        let kind = rect(pad, y, s(58.0), s(21.0));
        // 88 px, not 72: the current row draws its "2h 25m left" in semibold,
        // which is wider than the regular text the column was sized around and
        // used to spill left into the time range.
        let range = rect(pad + s(58.0), y, content_w - s(58.0) - s(88.0), s(21.0));
        let meta = rect(right - s(88.0), y, s(88.0), s(21.0));
        window_rows.push((kind, range, meta));
        y += s(21.0);
    }

    y += s(8.0);
    let rates_caption = rect(pad, y, content_w * 0.6, s(16.0));
    let rates_header = rect(pad + content_w * 0.6, y, content_w * 0.4, s(16.0));
    y += s(16.0) + s(4.0);
    let mut rate_rows = Vec::new();
    let column_w = s(62.0);
    for _ in 0..model.rates.len() {
        let name = rect(pad, y, content_w - column_w * 3.0, s(20.0));
        let mut amounts = [RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        }; 3];
        for (i, slot) in amounts.iter_mut().enumerate() {
            let end = right - column_w * (2.0 - i as f32);
            *slot = rect(end - column_w, y, column_w, s(20.0));
        }
        rate_rows.push((name, amounts));
        y += s(20.0);
    }

    y += s(5.0);
    let next_h = unsafe { measure_wrapped(dc, fonts.tiny, &model.next_rates, content_w as i32) };
    let next_rates = rect(pad, y, content_w, next_h as f32);
    y += next_h as f32 + s(12.0);

    let separator = rect(0.0, y, card_w, s(1.0));
    y += s(1.0) + s(3.0);

    let row_h = s(40.0);
    let switch_w = s(40.0);
    let switch_h = s(22.0);
    let mut switch_rows = Vec::new();
    for action in [Action::ToggleNotify, Action::ToggleAutostart] {
        let row = rect(s(8.0), y, card_w - s(16.0), row_h);
        let track = rect(
            right - switch_w,
            y + (row_h - switch_h) / 2.0,
            switch_w,
            switch_h,
        );
        hits.push((action, row));
        switch_rows.push((action, row, track));
        y += row_h;
    }

    let footer_h = s(34.0);
    let link_row = rect(s(8.0), y, card_w - s(16.0), footer_h);
    let link = rect(pad, y, content_w, footer_h);
    // The GitHub mark is a small icon button at the right end of the pricing
    // row, not a footer line of its own: a whole row for one link was too much
    // card. The pricing row's hit area stops short of the button.
    let github_btn = s(28.0);
    let github = rect(
        link_row.right as f32 - s(4.0) - github_btn,
        y + (footer_h - github_btn) / 2.0,
        github_btn,
        github_btn,
    );
    y += footer_h;
    hits.push((
        Action::OpenPricing,
        rect(
            link_row.left as f32,
            link_row.top as f32,
            github.left as f32 - s(8.0) - link_row.left as f32,
            footer_h,
        ),
    ));
    hits.push((Action::OpenGithub, github));

    let quit_row = rect(s(8.0), y, card_w - s(16.0), footer_h);
    let quit = rect(pad, y, content_w, footer_h);
    y += footer_h;
    hits.push((Action::Quit, quit_row));

    let card_h = y + s(10.0);

    Plan {
        card_w,
        card_h,
        title,
        local,
        utc,
        clock24,
        clock12,
        update,
        zone,
        dot: (pad + s(7.5), dot_y),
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
        radius: s(14.0),
    }
}

// --------------------------------------------------------------------------
// Render

/// Paint the card into `surface` and return a borrowed view of it.
///
/// The surface owns the DIB and the fonts, so a card that repaints every second
/// allocates nothing after the first frame (and nothing at all once the DPI
/// scale is stable). The returned [`Card`] borrows the surface — it is valid
/// until the next `paint` on the same surface, which is all
/// `UpdateLayeredWindow` needs, since it copies the pixels straight away.
pub fn paint(surface: &mut Surface, model: &Model, scale: f32) -> Option<Card> {
    let scale = scale.clamp(0.75, 4.0);
    unsafe {
        let screen = GetDC(null_mut() as HWND);
        if screen.is_null() {
            return None;
        }
        // Measurements need a DC before the bitmap can exist.
        let measure = CreateCompatibleDC(screen);
        if measure.is_null() {
            ReleaseDC(null_mut() as HWND, screen);
            return None;
        }

        // Layout is font-dependent (the pills are sized from their text), so
        // the fonts must be current before measuring. A scale change means
        // moving to another monitor, which is rare: rebuild then.
        if surface.hdc.is_null() || surface.scale != scale {
            surface.release();
            surface.fonts = Fonts::new(scale);
            surface.scale = scale;
        }

        let plan = plan(model, scale, measure, &surface.fonts);

        // Room for the shadow around the card.
        let margin_x = (22.0 * scale).round() as i32;
        let margin_top = (16.0 * scale).round() as i32;
        let margin_bottom = (28.0 * scale).round() as i32;
        let width = plan.card_w.round() as i32 + margin_x * 2;
        let height = plan.card_h.round() as i32 + margin_top + margin_bottom;

        SelectObject(measure, GetStockObject(DEFAULT_GUI_FONT) as HGDIOBJ);
        DeleteDC(measure);
        ReleaseDC(null_mut() as HWND, screen);

        if !surface.fit(width, height) {
            return None;
        }

        let hdc = surface.hdc;
        let bits = surface.bits;
        let fonts = &surface.fonts;

        let mut canvas = Canvas::new(width, height, margin_x, margin_top, bits);
        let colors = palette(model.dark);
        let card = RectF {
            x: 0.0,
            y: 0.0,
            w: plan.card_w,
            h: plan.card_h,
        };

        // Shadow, then the panel itself. The mask records where the card is
        // (and how much of each rim pixel it covers) so the shadow can be kept
        // out of the interior and the rounded corners stay smooth.
        canvas.shadow(
            RectF {
                x: -2.0 * scale,
                y: 3.0 * scale,
                w: card.w + 4.0 * scale,
                h: card.h,
            },
            plan.radius,
            18.0 * scale,
            colors.shade,
            colors.shadow_alpha,
            card,
            plan.radius,
        );
        // Reused buffer, zeroed: the card's shape is the same every frame but
        // the pixels under it are not, so stale coverage would show.
        surface.mask.fill(0);
        let mask = &mut surface.mask;
        {
            let (w, h) = (plan.card_w.ceil() as i32, plan.card_h.ceil() as i32);
            // The straight-sided middle of the card is fully opaque and has
            // coverage 1 for every pixel in this inset rectangle. Fill those
            // rows as a flat u32 memset instead of running the distance field
            // and blended paint over a quarter of a million pixels.
            let ix0 = (card.x.ceil() as i32).max(0);
            let ix1 = (card.right().floor() as i32).min(w);
            let iy0 = ((card.y + plan.radius).ceil() as i32).max(0);
            let iy1 = ((card.bottom() - plan.radius).floor() as i32).min(h);
            let solid =
                u32::from_le_bytes([colors.card.rgb.2, colors.card.rgb.1, colors.card.rgb.0, 255]);
            if ix1 > ix0 && iy1 > iy0 {
                let pixels = std::slice::from_raw_parts_mut(
                    surface.bits as *mut u32,
                    (width * height) as usize,
                );
                for y in iy0..iy1 {
                    let row = ((y + margin_top) * width + margin_x) as usize;
                    pixels[row + ix0 as usize..row + ix1 as usize].fill(solid);
                    mask[row + ix0 as usize..row + ix1 as usize].fill(255);
                }
            }
            for y in 0..h {
                for x in 0..w {
                    if y >= iy0 && y < iy1 && x >= ix0 && x < ix1 {
                        continue;
                    }
                    let coverage = rounded_coverage(x as f32, y as f32, card, plan.radius);
                    if coverage > 0.0 {
                        let i = ((y + margin_top) * width + x + margin_x) as usize;
                        mask[i] = (coverage * 255.0).round() as u8;
                        canvas.blend(x, y, colors.card.alpha(coverage));
                    }
                }
            }
        }
        canvas.stroke_round_rect(card, plan.radius, 1.0 * scale, colors.border);

        // Header pills.
        let draw_pill = |canvas: &mut Canvas, area: RECT, active: bool| {
            let pill = RectF {
                x: area.left as f32,
                y: area.top as f32,
                w: (area.right - area.left) as f32,
                h: (area.bottom - area.top) as f32,
            };
            let (bg, fg) = if active {
                (colors.toggle_active_bg, colors.toggle_active_fg)
            } else {
                (colors.toggle_bg, colors.toggle_fg)
            };
            canvas.fill_round_rect(pill, 6.0 * scale, bg);
            fg
        };
        let local_fg = draw_pill(&mut canvas, plan.local, model.zone == Zone::Local);
        let utc_fg = draw_pill(&mut canvas, plan.utc, model.zone == Zone::Utc);
        let h24_fg = draw_pill(&mut canvas, plan.clock24, !model.twelve_hour);
        let h12_fg = draw_pill(&mut canvas, plan.clock12, model.twelve_hour);
        draw_pill(&mut canvas, plan.update, false);

        // Hero.
        let accent = if model.peak { colors.peak } else { colors.off };
        canvas.fill_circle(plan.dot.0, plan.dot.1, 7.5 * scale, accent.alpha(0.22));
        canvas.fill_circle(plan.dot.0, plan.dot.1, 4.5 * scale, accent);

        // Timeline: row background, bands, then the now marker.
        canvas.fill_round_rect(plan.bar, 4.5 * scale, colors.track_bg);
        for segment in &model.segments {
            let x0 = plan.bar.x + segment.start as f32 / 1440.0 * plan.bar.w;
            let x1 = plan.bar.x + segment.end as f32 / 1440.0 * plan.bar.w;
            let color = if segment.kind == Kind::Peak {
                colors.peak
            } else {
                colors.off
            };
            canvas.fill_bar_slice(plan.bar, 4.5 * scale, x0, x1, color.alpha(0.95));
        }
        let now_x = plan.bar.x + (model.now_minute.clamp(0.0, 1440.0) / 1440.0) * plan.bar.w;
        canvas.fill_bar_slice(
            plan.bar,
            4.5 * scale,
            now_x - 2.0 * scale,
            now_x + 2.0 * scale,
            colors.card,
        );
        canvas.fill_bar_slice(
            plan.bar,
            4.5 * scale,
            now_x - 1.0 * scale,
            now_x + 1.0 * scale,
            colors.title,
        );

        // Row highlights, behind the rows' content.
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
                // Pills get a wash on their own shape; menu rows get a slightly
                // inset one so neighbouring rows do not touch.
                let pill = matches!(
                    hover,
                    Action::ZoneLocal
                        | Action::ZoneUtc
                        | Action::Clock24
                        | Action::Clock12
                        | Action::CheckUpdates
                        | Action::OpenGithub
                );
                let inset = if pill { 0.0 } else { 2.0 * scale };
                let radius = if pill { 6.0 * scale } else { 8.0 * scale };
                canvas.fill_round_rect(
                    RectF {
                        x: area.left as f32,
                        y: area.top as f32 + inset,
                        w: (area.right - area.left) as f32,
                        h: (area.bottom - area.top) as f32 - inset * 2.0,
                    },
                    radius,
                    colors.row_hover,
                );
            }
        }

        // Switches.
        for (action, _, track) in &plan.switch_rows {
            let on = match action {
                Action::ToggleNotify => model.notify,
                _ => model.autostart,
            };
            let track = RectF {
                x: track.left as f32,
                y: track.top as f32,
                w: (track.right - track.left) as f32,
                h: (track.bottom - track.top) as f32,
            };
            let fill = if on {
                colors.switch_on
            } else {
                colors.switch_off
            };
            canvas.fill_round_rect(track, track.h / 2.0, fill);
            let knob_r = track.h / 2.0 - 2.0 * scale;
            let knob_x = if on {
                track.right() - knob_r - 2.0 * scale
            } else {
                track.x + knob_r + 2.0 * scale
            };
            canvas.fill_circle(knob_x, track.y + track.h / 2.0, knob_r, colors.knob);
        }

        canvas.fill_rect(
            RectF {
                x: card.x,
                y: plan.separator.top as f32,
                w: plan.card_w,
                h: 1.0 * scale,
            },
            colors.border,
        );

        // Text last, so GDI composites glyphs against the finished background.
        // GDI takes bitmap coordinates, so re-apply the shadow margin here.
        let at = |area: RECT| RECT {
            left: area.left + margin_x,
            top: area.top + margin_top,
            right: area.right + margin_x,
            bottom: area.bottom + margin_top,
        };
        draw_text(
            hdc,
            fonts.title,
            colors.title,
            "DeepSeek Price Clock",
            at(plan.title),
            DT_LEFT,
        );
        draw_text(
            hdc,
            fonts.pill,
            local_fg,
            "Local",
            at(plan.local),
            DT_CENTER,
        );
        draw_text(hdc, fonts.pill, utc_fg, "UTC", at(plan.utc), DT_CENTER);
        draw_text(hdc, fonts.pill, h24_fg, "24h", at(plan.clock24), DT_CENTER);
        draw_text(hdc, fonts.pill, h12_fg, "12h", at(plan.clock12), DT_CENTER);
        draw_text(
            hdc,
            fonts.tiny,
            colors.faint,
            &model.update_line,
            at(plan.update),
            DT_CENTER,
        );
        draw_text(
            hdc,
            fonts.caption,
            colors.muted,
            &model.zone_caption,
            at(plan.zone),
            DT_LEFT,
        );
        draw_text(
            hdc,
            fonts.badge,
            colors.strong,
            &model.badge,
            at(plan.badge),
            DT_LEFT,
        );
        draw_text(
            hdc,
            fonts.big,
            colors.title,
            &model.countdown,
            at(plan.count),
            DT_LEFT,
        );
        draw_text(
            hdc,
            fonts.body,
            colors.muted,
            &model.until,
            at(plan.until),
            DT_LEFT,
        );

        // The timeline marks stay 24-hour positions either way; only the label
        // style changes, and 12-hour gets short am/pm so five of them still fit.
        let ticks = if model.twelve_hour {
            ["12a", "6a", "12p", "6p", "12a"]
        } else {
            ["00", "06", "12", "18", "24"]
        };
        for (i, label) in ticks.iter().enumerate() {
            let fraction = i as f32 / 4.0;
            let center =
                plan.ticks.left as f32 + fraction * (plan.ticks.right - plan.ticks.left) as f32;
            // The end labels sit on the bar's ends, not centred on them, so
            // they are not drawn outside the card.
            let (x, align) = match i {
                0 => (plan.ticks.left as f32, DT_LEFT),
                4 => (plan.ticks.right as f32 - 60.0 * scale, DT_RIGHT),
                _ => (center - 30.0 * scale, DT_CENTER),
            };
            let area = rect(x, plan.ticks.top as f32, 60.0 * scale, 14.0 * scale);
            draw_text(hdc, fonts.tiny, colors.faint, label, at(area), align);
        }

        draw_text(
            hdc,
            fonts.caption,
            colors.muted,
            &model.windows_caption,
            at(plan.windows_caption),
            DT_LEFT,
        );
        for (i, window) in model.windows.iter().enumerate() {
            if i >= plan.window_rows.len() {
                break;
            }
            let (kind, range, meta) = plan.window_rows[i];
            let kind_color = if window.kind == Kind::Peak {
                colors.peak
            } else {
                colors.off
            };
            let font = if window.current {
                fonts.strong
            } else {
                fonts.body
            };
            let meta_font = if window.current {
                fonts.strong
            } else {
                fonts.caption
            };
            let label = if window.kind == Kind::Peak {
                "Peak"
            } else {
                "Off-peak"
            };
            draw_text(hdc, font, kind_color, label, at(kind), DT_LEFT);
            draw_text(hdc, font, colors.strong, &window.range, at(range), DT_LEFT);
            draw_text(
                hdc,
                meta_font,
                colors.faint,
                &window.meta,
                at(meta),
                DT_RIGHT,
            );
        }

        draw_text(
            hdc,
            fonts.caption,
            colors.muted,
            &model.rates_caption,
            at(plan.rates_caption),
            DT_LEFT,
        );
        draw_text(
            hdc,
            fonts.caption,
            colors.muted,
            &model.rates_header,
            at(plan.rates_header),
            DT_RIGHT,
        );
        for (i, rate) in model.rates.iter().enumerate() {
            if i >= plan.rate_rows.len() {
                break;
            }
            let (name, amounts) = &plan.rate_rows[i];
            draw_text(
                hdc,
                fonts.body,
                colors.strong,
                &rate.name,
                at(*name),
                DT_LEFT,
            );
            for (slot, amount) in amounts.iter().zip(rate.amounts.iter()) {
                draw_text(hdc, fonts.body, colors.strong, amount, at(*slot), DT_RIGHT);
            }
        }
        draw_wrapped(
            hdc,
            fonts.tiny,
            colors.faint,
            &model.next_rates,
            at(plan.next_rates),
        );

        for (action, row, _) in &plan.switch_rows {
            let label = match action {
                Action::ToggleNotify => "Notify me when prices switch",
                _ => "Start with Windows",
            };
            let area = rect(
                plan.link.left as f32,
                row.top as f32,
                (plan.link.right - plan.link.left) as f32 - 52.0 * scale,
                (row.bottom - row.top) as f32,
            );
            draw_text(hdc, fonts.body, colors.strong, label, at(area), DT_LEFT);
        }
        draw_text(
            hdc,
            fonts.body,
            colors.strong,
            "Open pricing page \u{2192}",
            at(plan.link),
            DT_LEFT,
        );
        // GitHub: the octocat is a small icon button at the right end of the
        // pricing row. The mask is pre-rasterised at build time and blitted
        // 1:1, so it costs a few hundred blends per frame, no vector work.
        let icon_px = (16.0 * scale).round() as i32;
        let (mask_size, alpha) = github_mask(icon_px);
        let icon_left = plan.github.left as f32
            + ((plan.github.right - plan.github.left) as f32 - mask_size as f32) / 2.0;
        let icon_top = plan.github.top as f32
            + ((plan.github.bottom - plan.github.top) as f32 - mask_size as f32) / 2.0;
        canvas.blit_mask(alpha, mask_size, icon_left, icon_top, colors.strong);
        draw_text(
            hdc,
            fonts.body,
            colors.strong,
            "Quit",
            at(plan.quit),
            DT_LEFT,
        );

        canvas.seal(mask);

        // The surface keeps its DC and fonts across repaints, so the only
        // cleanup here is to leave the DC with a stock font selected rather
        // than one of ours. Otherwise the next frame's text pass would start
        // with a handle we might later delete out from under it.
        SelectObject(hdc, GetStockObject(DEFAULT_GUI_FONT) as HGDIOBJ);

        let offset_hits = plan
            .hits
            .iter()
            .map(|(action, area)| {
                (
                    *action,
                    RECT {
                        left: area.left + margin_x,
                        top: area.top + margin_top,
                        right: area.right + margin_x,
                        bottom: area.bottom + margin_top,
                    },
                )
            })
            .collect();

        Some(Card {
            hdc,
            bits,
            width,
            height,
            card_w: plan.card_w.round() as i32,
            card_h: plan.card_h.round() as i32,
            offset_x: margin_x,
            offset_y: margin_top,
            hits: offset_hits,
        })
    }
}
