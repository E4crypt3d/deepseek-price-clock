<p align="center">
  <img src="assets/deepseek_logo.svg" alt="DeepSeek Price Clock" width="132" height="97">
</p>

# DeepSeek Price Clock

A GNOME Shell extension, a Windows 11 tray clock and a macOS menu bar app for
DeepSeek's peak and off-peak API pricing: the same rules and the same clock on
all three.

DeepSeek charges roughly half price when it is off-peak. This keeps that fact in
sight: a whale and a countdown in the GNOME top bar, the same whale in the
Windows notification area, or a whale in the macOS menu bar that opens the same
clock as a card. Green means off-peak, red means peak, and all show how long is
left.

**Jump to:** [Previews](#previews) · [What it shows](#what-it-shows) ·
[Install](#install) · [macOS](#macos) · [Windows 11](#windows-11) ·
[Pricing rules](#pricing-rules-implemented) · [Tests](#tests) · [Files](#files) ·
[Changelog](CHANGELOG.md)

> **Credit:** the pricing rules (the peak/off-peak window model, the weekend and
> Chinese-holiday handling, and the rate table) are ported from
> **[@deepakness](https://github.com/deepakness)**'s browser extension
> [deepakness/deepseek-price-clock](https://github.com/deepakness/deepseek-price-clock),
> where that work originated. Everything else here (the GNOME extension, the
> Windows clock and the tests) is this project's own. MIT licensed, with the
> original copyright notice kept in [`LICENSE`](LICENSE).

## Previews

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/preview-dark.png" alt="GNOME Shell menu in the dark theme" width="330"><br>
      <sub><b>GNOME Shell</b> · dark</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/windows-card-dark.png" alt="Windows 11 card in the dark theme" width="330"><br>
      <sub><b>Windows 11</b> · dark</sub>
    </td>
  </tr>
  <tr>
    <td align="center">
      <img src="docs/preview-light.png" alt="GNOME Shell menu in the light theme" width="330"><br>
      <sub><b>GNOME Shell</b> · light</sub>
    </td>
    <td align="center">
      <img src="docs/windows-card-light.png" alt="Windows 11 card in the light theme" width="330"><br>
      <sub><b>Windows 11</b> · light</sub>
    </td>
  </tr>
</table>

*Rendered from this repo's own styling and drawing code (`stylesheet.css` for
GNOME and `windows/rust/src/paint.rs` for Windows), not live screenshots. Both
follow the system theme. The Windows renders use the build machine's fallback
typeface; on Windows the card is drawn in Segoe UI.*

## What it shows

**GNOME** puts the whale and the countdown in the top bar: `3:12` counting
down to the next flip, and `12:45` once under an hour. **Windows** has no supported way to put live
text in the taskbar, so the tray icon's tooltip carries the countdown and
clicking the whale opens the card. **macOS** does the same in the menu bar: the
whale's tooltip carries the countdown and clicking it opens the card.

**Click the indicator or the whale** for:

- current state badge with a status dot, and a live `h:mm:ss` countdown
- when the next window opens, in Local or UTC, and in 24-hour or 12-hour
  form (both toggles are in the header)
- a 24-hour timeline of peak/off-peak segments with a "now" marker
- the current price window and the next three, with durations
- current per-1M-token rates for V4.1 Flash and V4 Pro, plus the rates that start
  at the flip
- a switch for notifications when the price flips
- links to DeepSeek's official pricing page and to the project on GitHub, with
  the octocat beside it
- the version and a tiny update control tucked into an existing row (the GitHub
  row in GNOME; the header row next to the 24h/12h pills on Windows and macOS;
  the headline row in the PowerShell fallback), so it adds no width or height

Each build checks GitHub for a newer release once a day in the background and
installs it without asking. The tiny version control is also a manual checker:
click it (or the PowerShell headline) to check now; it shows `Up to date`,
`Check failed`, or the version being installed. GNOME installs the new bundle
in place and picks it up at the next login; Windows swaps the `.exe` and
relaunches; macOS replaces the `.app` bundle and relaunches; the PowerShell
fallback updates its scripts and restarts. Checks are silent when automatic,
tolerate clock skew, offline runs, rate limits and malformed responses, and
never leave a partial download in place.

On Windows and macOS the card adds a **Start with Windows** / **Start at login**
switch, a small octocat button for GitHub, and **Quit**, and remembers the
notification, Local/UTC and 12/24-hour choices between sessions.

## Install

One line, downloading the latest release and installing it. No browser, no
unzipping:

```bash
curl -fsSL -o /tmp/dsc.zip \
  "https://github.com/E4crypt3d/deepseek-price-clock/releases/latest/download/deepseek-price-clock@e4crypt3d.github.io.shell-extension.zip" \
  && gnome-extensions install --force /tmp/dsc.zip \
  && gnome-extensions enable deepseek-price-clock@e4crypt3d.github.io
```

Or install a zip you already have:

```bash
gnome-extensions install --force deepseek-price-clock@e4crypt3d.github.io.shell-extension.zip \
  && gnome-extensions enable deepseek-price-clock@e4crypt3d.github.io
```

Or from source:

```bash
git clone https://github.com/E4crypt3d/deepseek-price-clock.git
cd deepseek-price-clock
./install.sh
```

Then **log out and back in**. GNOME only scans the extensions directory at login,
so a hand-installed extension cannot be hot-loaded — that relogin is also when
updated code replaces the version already running. The `enable` step above is
not optional: `gnome-extensions install` only copies the files in, it does not
add the extension to your enabled list. Enabling records it there, so it appears
at the right end of the top bar at the next login (or immediately, if the shell
already knows the extension from an earlier install).

Requirements: GNOME Shell 45–51 with `glib-compile-schemas` and `gnome-extensions`
(part of `glib2`/`gnome-shell`). Tested on Ubuntu with GNOME Shell 50.1 on Wayland.

Update after `git pull`: re-run `./install.sh` and log out and back in again.
Installed copies also update themselves: the extension checks GitHub once a
day, installs any newer release bundle, and shows the pending version in the
tiny version control on the GitHub row; the next login runs it.

## macOS

The same clock runs from the [`macos/`](macos/) folder as a native Rust menu bar
app. It is self-contained and built by its own workflow, separate from the
Windows and GNOME pipelines. No installer, no admin rights, no service, no
webview.

Download `DeepSeekPriceClock-macos-universal.zip` from the release page, unzip
it and move `DeepSeekPriceClock.app` into `/Applications` or `~/Applications`.
Or install the latest release in one line:

```bash
curl -fsSL https://raw.githubusercontent.com/E4crypt3d/deepseek-price-clock/main/macos/install.sh | bash
```

The bundle is a universal binary (Apple Silicon and Intel) and ad-hoc signed,
not notarised; if macOS quarantines it, right-click → **Open** once or run
`xattr -dr com.apple.quarantine ~/Applications/DeepSeekPriceClock.app`. Use
**Start at login** in the card to manage a per-user LaunchAgent, and **Quit** to
stop it. The app also checks GitHub once a day and updates itself: it downloads
and unpacks the newer universal bundle first, swaps the `.app` in place (or into
`~/Applications` if the current location is not writable), clears quarantine
and relaunches. Click the tiny version pill in the header row to check
immediately.

From source (on macOS with Xcode command line tools and Rust):

```bash
./macos/build-app.sh
open macos/dist/DeepSeekPriceClock.app
```

Performance is part of the build: no webview, a 20 s tray timer, a 1 s card
timer only while the card is open, cached fonts and icon, and a CI benchmark gate
on the per-tick model build and layout. See [`macos/README.md`](macos/README.md)
for details, tests and the files.

## Windows 11

The same clock runs from the [`windows/`](windows/) folder. There are two builds:
the native `DeepSeekPriceClock.exe` (a small Rust program that draws the card) and
a PowerShell 5.1 fallback that runs on the .NET Framework that ships with Windows.
Both read the same rules and show the same whale; the native build is the one with
the card above, and the PowerShell fallback keeps the simpler tray menu.

No installer, no admin rights, no service, no dependencies. Each release attaches
`DeepSeekPriceClock.exe` on its own, and also ships it alongside the PowerShell
build and the tests in `deepseek-price-clock-windows.zip`.

```powershell
# the whole install: run the exe
.\DeepSeekPriceClock.exe

# or the fallback, from the zip or the repo
powershell -NoProfile -ExecutionPolicy Bypass -File .\windows\install.ps1 -StartNow
```

Use **Start with Windows** in the card to have it come back at login, and **Quit**
to stop it. Only one copy runs at a time, and the whale comes back if Explorer
restarts. Windows 11 hides new tray icons in the overflow chevron until you drag
the whale onto the taskbar.

The native clock checks GitHub once a day and updates itself silently through a
hidden helper that waits for the old process to exit, replaces the exe (or
installs to `%LOCALAPPDATA%\DeepSeekPriceClock` when the original folder is not
writable), and relaunches. The PowerShell fallback does the same for its
scripts and restarts from the existing headline row, which also shows the
version. Click the tiny version pill on the card header (or the PS headline)
to check immediately.

The card follows the Windows app theme, light or dark, and is per-monitor DPI
aware. See [`windows/README.md`](windows/README.md) for the details, the preview
command and the test commands.

## Light and dark

All three platforms follow the system theme: GNOME uses the shell's light or
dark variant, Windows uses the app theme, macOS follows the system appearance. Colors switch automatically when you change
it, and live if you flip it while the popup is open. The panel keeps a green/red
countdown with enough contrast on either theme, and the timeline and its "now"
marker are drawn in the matching palette. The Windows and macOS cards have their own light and
dark palettes rather than inheriting a menu style.

## Pricing rules implemented

These mirror DeepSeek's billing windows and the upstream extension exactly:

- Peak windows are fixed **UTC** times: **01:00–04:00** and **06:00–10:00**
  (09:00–12:00 and 14:00–18:00 Beijing time). Everything else is off-peak.
- Since **2026-08-23 00:00 Beijing**, the split only applies **Monday–Friday
  Beijing time**. Saturdays and Sundays are off-peak all day.
- Chinese public holidays are off-peak all day. The calendar is the State
  Council's yearly arrangement, stored as Beijing dates in `CN_HOLIDAYS` in
  `price.js`: 2026 Mid-Autumn/National Day and the full 2027 list
  (国办发明电〔2026〕10号).
- Make-up workdays (weekend days that become working days, e.g. 2027-01-31,
  2027-02-14, 2027-05-08, 2027-09-26, 2027-10-09) are treated as weekends and
  billed off-peak, same as upstream. DeepSeek's docs describe peak pricing as
  Monday–Friday, so this is the expected reading, but it is not modelled
  separately.

Each year the State Council publishes the next year's arrangement in early
November. Add the dates to `CN_HOLIDAYS` in `price.js`, then re-run
`./install.sh`. The Windows and macOS pricing modules each have their own copy
of the same list (`macos/rust/src/pricing.rs` for macOS).

## Tests

The GNOME pricing logic has no shell dependencies, so it runs under plain Node:

```bash
npm test
```

`tests/price.test.mjs` covers the switch instants to the millisecond, the
weekend-rule start, every 2027 holiday plus the days around them, the
`nextSwitch`/`currentWindowStart`/`windowList` invariants the menu relies on,
and the 24-hour bar across half-hour, negative and beyond-12h UTC offsets, plus
a year of hourly samples asserting every reported flip is real.

The Windows side has its own suites: the Rust pricing module (`cargo test --lib`,
which also covers the timeline and window-list helpers the card uses) and 42
PowerShell checks. Both sweep 17,520 hourly instants over 2026 and 2027 and
assert every reported flip is real, matching `price.js`. See
[`windows/README.md`](windows/README.md) for the commands.

The macOS app is tested the same way, independently of the other platforms:

```bash
cargo test --manifest-path macos/rust/Cargo.toml --lib
```

See [`macos/README.md`](macos/README.md) for the CI benchmark and the universal
app build.

## Releases

Every push that touches the extension code on `main` runs
`.github/workflows/release.yml`. It first runs each platform's tests on its own
runner: the GNOME extension on Ubuntu and the Windows clock on Windows. Only if
both pass does it build the bundle from the version in `package.json`, check it
contains `metadata.json` at the root and the compiled schema, package the native
`.exe` and the PowerShell scripts as well, then create the tag and a GitHub
release with both zip files attached. The version is not inferred from tags:
bump `package.json` and push, and that is the release.

A manual run from the Actions tab releases whatever version `package.json`
holds. Add `[skip release]` to a commit message to land code without cutting a
release.

The macOS workflow (`.github/workflows/macos.yml`) runs independently on
`macos/**` changes: pricing and model tests, the performance gate, and the
universal app bundle. When a release is published it attaches
`DeepSeekPriceClock-macos-universal.zip` to that release.

## Updates

All builds check the GitHub release API once a day and update themselves, with
no user action required. Builds older than 1.3.0 do not have the updater yet,
so each user updates to 1.3.0 once by hand (or installs it fresh); every later
release arrives automatically. The check is rate-limited by a stored timestamp
(GSettings for GNOME, `HKCU\Software\DeepSeekPriceClock\LastUpdateCheck` for
Windows and the PowerShell fallback, `NSUserDefaults` for macOS), runs in the
background, and treats errors, offline runs, malformed JSON, invalid tags and
clock skew as retry-after-a-day failures rather than breaking the clock.

The tiny version/update control is placed in an existing row so the menu and
card keep their original width and height. Clicking it performs an immediate
check. GNOME downloads and installs the extension bundle with
`gnome-extensions install --force`; Windows downloads and validates the PE
`DeepSeekPriceClock.exe` over WinHTTP and swaps it with a hidden PowerShell
helper; macOS downloads and validates/unpacks the universal `.app` with `ditto`
before swapping and relaunching; the PowerShell fallback updates its `.ps1`
files from `deepseek-price-clock-windows.zip` and restarts.

## Notifications

The extension notifies you when pricing flips, at most once per flip, and only
if the flip was noticed within five minutes (so waking a sleeping laptop does not
fire a stale alert). The switch is in the menu; the setting is stored in GSettings
under `org.gnome.shell.extensions.deepseek-price-clock` (`notify`, `timezone`).

The Windows card has the same notification switch, shown as a normal toast, and
stores it under `HKCU\Software\DeepSeekPriceClock`. The macOS card shows a
macOS notification and stores its settings in `NSUserDefaults` (`Zone`, `Notify`,
`Clock12`).

## Files

| File | Purpose |
| --- | --- |
| `extension.js` | panel button, menu, countdown timer, timeline drawing, notifications, update check |
| `price.js` | pricing logic: windows, weekend/holiday rules, rate table |
| `update.js` | release-tag parsing and version comparison for the GNOME update check |
| `stylesheet.css` | menu and panel styling |
| `schemas/*.gschema.xml` | GSettings schema (`notify`, `timezone`, `last-kind`) |
| `install.sh` | copies the files into `~/.local/share/gnome-shell/extensions/` |
| `tests/price.test.mjs` | edge-case tests for the pricing logic (`npm test`) |
| `tests/update.test.mjs` | version/release-tag tests for the GNOME update check |
| `tests/version.test.mjs` | keeps the version copies in package/manifest/metadata/PowerShell in sync |
| `docs/` | HTML/CSS source of the GNOME previews, and the rendered images above |
| `windows/` | the Windows 11 clock: native Rust tray app with the card, PowerShell fallback, and their own tests |
| `macos/` | the macOS menu bar app: native Rust/AppKit card, universal bundle script, tests and CI workflow |
| `assets/deepseek_logo.svg` | the DeepSeek whale: the GNOME panel icon and the Windows tray mark |
| `assets/github_logo.svg` | the GitHub mark used by both apps' links |
| `windows/rust/assets/` | generated: the exe icon, the tray masks and the GitHub masks |
| `windows/tools/make-icons.py` | rebuilds those assets from the SVGs in `assets/` |
| `macos/rust/assets/` | generated: macOS whale masks, octocat PNGs and app icon |
| `macos/tools/make-icons.py` | rebuilds the macOS assets from the SVGs in `assets/` |
| `CHANGELOG.md` | release notes, newest first |

## Uninstall

```bash
gnome-extensions disable deepseek-price-clock@e4crypt3d.github.io
rm -rf ~/.local/share/gnome-shell/extensions/deepseek-price-clock@e4crypt3d.github.io
```

Windows: **Quit** from the card, then delete the `.exe`. If you used
`install.ps1`, also run `install.ps1 -Uninstall` to remove the Startup shortcut.

macOS: turn off **Start at login** in the card (or remove
`~/Library/LaunchAgents/com.e4crypt3d.deepseek-price-clock.plist`), **Quit**, then
delete `DeepSeekPriceClock.app`.

## Credits

This extension exists because of **[deepakness](https://github.com/deepakness)**, who
wrote [deepseek-price-clock](https://github.com/deepakness/deepseek-price-clock) for
Chrome and Firefox. The peak/off-peak windows, the August 2026 weekday-only rule, the
holiday handling, the countdown and flip-notification behaviour, and the per-model
rates in `price.js` were all taken from that project. See it first, and star it.

- Original extension and pricing logic: [deepakness/deepseek-price-clock](https://github.com/deepakness/deepseek-price-clock), MIT © 2026 deepakness.
- GNOME Shell port, menu, timeline and Windows/macOS card rendering: this repository.
- Holiday calendar: General Office of the State Council of the PRC.

Not affiliated with DeepSeek.
