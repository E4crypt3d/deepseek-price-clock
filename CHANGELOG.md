# What's new

Everything that changed in DeepSeek Price Clock, newest first.

## 1.3.0 - 19 December 2026

### New

- **Automatic updates, with a tiny manual check and the version in view.**
  All three apps now check GitHub for a newer release once a day in the
  background and install it without the user needing to do anything:
  - **GNOME:** checks the latest release, downloads the extension bundle and
    installs it with `gnome-extensions install --force`; the new version loads
    at the next login. The current version and a refresh button sit in the
    GitHub link row of the menu, so they add no height or width. Clicking the
    version checks immediately and shows `Up to date`, `Check failed`, or the
    version installed ready for the next login.
  - **Windows:** checks the GitHub release API and downloads
    `DeepSeekPriceClock.exe` over WinHTTP (no new dependencies). A hidden
    PowerShell helper waits for the old process to exit, swaps the exe in place
    (falling back to `%LOCALAPPDATA%\DeepSeekPriceClock` when the original
    folder is not writable) and restarts it. The version and refresh control
    share the existing second header row next to the 24h/12h pills; no card
    size changes.
  - **macOS:** checks the release API with the system `curl`, downloads and
    unpacks the universal bundle with `ditto` before the running app exits
    (validating the archive so a bad download never leaves the app missing),
    then a detached helper replaces the `.app` in place or falls back to
    `~/Applications`, clears quarantine and relaunches. Its version/update pill
    shares the second header row next to the 24h/12h pills.
  - **PowerShell fallback:** its version sits on the existing headline row
    (no extra menu item); clicking the headline checks now, and a daily
    background check updates the scripts in place and restarts the clock.
  - Update checks are rate-limited to once a day, tolerate malformed JSON,
    bad versions, HTTP errors, clock skew, oversized responses and offline
    runs, and show a failed check only when requested manually.
- **Version checking is tested.** `tests/update.test.mjs`, the Rust update
  modules' unit tests and `tests/version.test.mjs` now cover version
  comparison, release-tag parsing, update scheduling and the version copies
  in `package.json`, `metadata.json`, both Cargo manifests and the PowerShell
  script.

Builds older than 1.3.0 have no updater yet, so update to 1.3.0 once manually;
every later release arrives automatically.

## 1.2.0 - 15 December 2026

### New

- **macOS menu bar app.** A native Rust/AppKit whale in the menu bar opens the
  same card as the GNOME and Windows clocks, with Local/UTC, 24h/12h,
  notifications, Start at login and Quit. Ships as a universal (Apple Silicon +
  Intel) `.app` bundle built by its own GitHub Actions workflow and attached to
  releases.

### Better

- **Price flips are noticed promptly.** Windows, macOS and the PowerShell
  fallback reschedule the tray timer to wake 50 ms after the next flip instead
  of waiting up to 20 s; GNOME schedules its next tick at flip time and sleeps
  at minute boundaries while the card is closed, cutting idle wakes from 86,400
  a day to ~15,600 on weekdays and ~1,400 on weekends.
- **Faster Windows card repaint.** The native card paints about 2.8x faster
  (24.1 ms -> 8.5 ms in `--bench`) with pixel-identical output: shadow pixels
  under the opaque card are skipped, opaque fills bypass alpha blending, and
  the interior is filled as a flat write. Release builds use `opt-level = 3`.
- **Fewer allocations and rebuilds.** macOS caches pill widths and card layout
  until the next-rates line changes and guards re-entrant AppKit callbacks;
  GNOME skips unchanged label writes, style-class churn and minute-stable date
  formatting; Windows reuses its click-area allocation.

## 1.1.1 - 3 December 2026

### New

- **A GitHub link in both apps.** The GNOME menu gets a "GitHub ↗" item with
  the octocat beside it, and the Windows card gets a small octocat button at
  the end of the pricing row. Both open
  [github.com/E4crypt3d](https://github.com/E4crypt3d).

### Changed

- **The 12/24-hour switch moved into the card header**, as the same two pills
  the GNOME menu uses, so it no longer takes a settings row of its own.
- **The icon is DeepSeek's own whale now.** The GNOME top bar shows the real
  DeepSeek mark from DeepSeek's logo (instead of the 🐳 emoji), and the Windows
  notification area shows the same whale rasterised fresh for every tray size
  Windows can ask for (16–64 px, up to 400 % scaling). Both stay green while
  off-peak and red while peak, in light and dark variants.

### Better

- **The whale is no longer stretched in the top bar.** GNOME draws an icon into
  a square box and does not letterbox it, so the wide mark (23.16:17.04) was
  squashed to fill that square. The extension now hands the shell a square
  document with the whale centred, so it keeps its real proportions at 1.091em
  tall like the other status icons.
- **Nothing costs more.** The panel icon variants are built once and swapped by
  reference, so the per-second tick still only writes the countdown text; the
  tray masks are pre-rendered coverage (11 KB total) and the icon is rebuilt
  only when the state, theme or DPI changes; the card's octocat is one 1:1
  mask blit per frame.
- **The card is two rows shorter**, so it repaints about a tenth faster.
- **The pricing lookups are much faster and stop allocating.** Both ports were
  formatting a date string on every holiday check and building a `Date` (or
  `String`) per switch candidate. They now compare whole-day numbers instead:
  the same answers, but `kind_at` is ~24x faster, the window-start walk ~19x
  faster with the allocations gone, and the GNOME equivalents 2-9x faster. The
  rules themselves are unchanged, verified against the previous implementation
  across every minute from 2025 to 2029.

## 1.1.0 - 1 December 2026

### New

- **12-hour or 24-hour time, your choice.** Both the GNOME menu and the Windows
  card now have a switch for it, and they remember what you picked. The
  timeline labels follow along: `00 06 12 18 24` becomes `12a 6a 12p 6p 12a`.
- **The whale is the icon now.** On Windows the notification area shows the
  project's whale instead of a plain coloured dot: green while off-peak, red
  while peak. The app itself has a proper icon too, so it looks right in
  Explorer and Alt-Tab.
- **The app can tell you what it is.** Right-click the exe → **Properties** →
  **Details** now shows the author, a description and the version, like any
  other Windows program.

### Better

- **The Windows card opens and refreshes about six times faster.** Same
  appearance, a fraction of the work, so it appears instantly and sips less
  CPU while it's open.
- **Less going on in the background.** The GNOME extension no longer rebuilds
  its menu while the menu is shut, and the Windows clock no longer re-reads its
  settings on every tick. Both were doing work nobody could see.
- **The tray icon follows your theme**: a deeper green and red on a light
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
  new version somewhere else, run it once; it takes over the startup entry, so
  the next login starts the new build.
- **The GNOME menu's price link went to a third-party site.** It now opens
  DeepSeek's official pricing page, the same one the Windows build uses.

## 1.0.5 - 26 November 2026

- The Windows clock is now a proper card that matches the GNOME menu (rounded
  corners, a soft shadow, the Local/UTC switch, the coloured timeline and real
  toggles) instead of a plain menu.

## 1.0.4 - 21 November 2026

- The Windows `.exe` is attached to releases on its own, as well as inside the
  Windows zip.

## 1.0.3 - 21 November 2026

- **Windows 11 support.** A tray clock in the notification area, first as a
  PowerShell script and then as a small native app that shares the same pricing
  rules as the GNOME extension.

## 1.0.2 - 21 November 2026

- Fixed the release packaging step, which was producing no usable output.

## 1.0.1 - 21 November 2026

- Works with GNOME Shell 51.

## 1.0.0 - 21 November 2026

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
[releases page](https://github.com/E4crypt3d/deepseek-price-clock/releases).
For the reasoning behind a change, the commit history is the place to look.
