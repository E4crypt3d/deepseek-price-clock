# What's new

Everything that changed in DeepSeek Price Clock, newest first.

## 1.1.0 — 1 December 2026

### New

- **12-hour or 24-hour time, your choice.** Both the GNOME menu and the Windows
  card now have a switch for it, and they remember what you picked. The
  timeline labels follow along — `00 06 12 18 24` becomes `12a 6a 12p 6p 12a`.
- **The whale is the icon now.** On Windows the notification area shows the
  project's whale instead of a plain coloured dot: green while off-peak, red
  while peak. The app itself has a proper icon too, so it looks right in
  Explorer and Alt-Tab.
- **The app can tell you what it is.** Right-click the exe → **Properties** →
  **Details** now shows the author, a description and the version, like any
  other Windows program.

### Better

- **The Windows card opens and refreshes about six times faster.** Same
  appearance, a fraction of the work — so it appears instantly and sips less
  CPU while it's open.
- **Less going on in the background.** The GNOME extension no longer rebuilds
  its menu while the menu is shut, and the Windows clock no longer re-reads its
  settings on every tick. Both were doing work nobody could see.
- **The tray icon follows your theme** — a deeper green and red on a light
  taskbar, so it stays readable either way.
- **The icon stays sharp at every size**, including the large thumbnails
  Explorer uses.

### Fixed

- **Text on the Windows card looked jagged.** It's properly smoothed now.
- **The Windows clock slowly used more memory while its card was open.** It
  doesn't any more.
- **"2h 25m left" ran into the time range next to it.** The columns no longer
  overlap.
- **Autostart kept launching the old version after an update.** If you unpack a
  new version somewhere else, run it once — it takes over the startup entry, so
  the next login starts the new build.
- **The GNOME menu's price link went to a third-party site.** It now opens
  DeepSeek's official pricing page, the same one the Windows build uses.

## 1.0.5 — 26 November 2026

- The Windows clock is now a proper card that matches the GNOME menu — rounded
  corners, a soft shadow, the Local/UTC switch, the coloured timeline and real
  toggles — instead of a plain menu.

## 1.0.4 — 21 November 2026

- The Windows `.exe` is attached to releases on its own, as well as inside the
  Windows zip.

## 1.0.3 — 21 November 2026

- **Windows 11 support.** A tray clock in the notification area, first as a
  PowerShell script and then as a small native app that shares the same pricing
  rules as the GNOME extension.

## 1.0.2 — 21 November 2026

- Fixed the release packaging step, which was producing no usable output.

## 1.0.1 — 21 November 2026

- Works with GNOME Shell 51.

## 1.0.0 — 21 November 2026

The first release: the GNOME Shell extension.

- A peak/off-peak countdown in the top bar, and a menu with the live countdown,
  a 24-hour timeline, the next four price windows and the per-1M-token rates.
- A Local/UTC switch, notifications when the price flips, and light and dark
  themes.
- Pricing rules ported from
  [deepakness/deepseek-price-clock](https://github.com/deepakness/deepseek-price-clock),
  including the fixed UTC peak windows, the August 2026 weekday-only rule and
  the State Council holiday calendar.

---

Older releases are also on the
[releases page](https://github.com/E4crypt3d/deepseek-price-clock-gnome/releases).
For the reasoning behind a change, the commit history is the place to look.
