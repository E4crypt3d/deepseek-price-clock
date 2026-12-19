# DeepSeek Price Clock for macOS

The macOS side of [deepseek-price-clock](https://github.com/E4crypt3d/deepseek-price-clock):
a whale in the menu bar that opens the same price clock the GNOME extension and
Windows tray clock show, with the status dot, live countdown, 24-hour timeline,
next four windows and current rates, drawn as a native AppKit card that follows
the system light or dark appearance.

The whale is green when off-peak and red when peak. Hover it for the countdown;
click it for the card.

It is a small native Rust app (`macos/rust/`), self-contained like `windows/`: it
does not share build files or source with the GNOME extension or the Windows
clock. No installer, no admin rights, no background service, no webview.

## Install

Download `DeepSeekPriceClock-macos-universal.zip` from the release page, unzip
it, and move `DeepSeekPriceClock.app` to `/Applications` (or `~/Applications`).
The app checks GitHub once a day, downloads and validates the newer universal
bundle first, swaps it in place (falling back to `~/Applications` if the folder
is not writable), clears quarantine and relaunches. The version pill in the
header row checks immediately.
Or use the one-line install script:

```bash
curl -fsSL https://raw.githubusercontent.com/E4crypt3d/deepseek-price-clock/main/macos/install.sh | bash
```

The bundle is ad-hoc signed, not notarised. If macOS quarantines a manual
download, right-click the app and choose **Open** once, or clear the flag:

```bash
xattr -dr com.apple.quarantine ~/Applications/DeepSeekPriceClock.app
```

Then click the whale in the menu bar. Use **Start at login** in the card to add
a per-user LaunchAgent (`~/Library/LaunchAgents/com.e4crypt3d.deepseek-price-clock.plist`),
and **Quit** to stop the clock. Only one copy runs at a time.

## Build from source

On macOS with the Xcode command line tools and Rust:

```bash
./macos/build-app.sh
open macos/dist/DeepSeekPriceClock.app
```

The script builds both `aarch64-apple-darwin` and `x86_64-apple-darwin`, fuses
them into one universal binary with `lipo`, creates the `.icns` from
`macos/rust/assets/app-icon-1024.png`, writes `Info.plist` (`LSUIElement`, so no
Dock icon), ad-hoc signs the bundle and zips it. The release workflow runs the
same script on a macOS runner and attaches the zip to the GitHub release.

## Using it

- Click the whale, with either button, to open the card. Click it again, press
  **Esc**, or click anywhere else to close it.
- **Local / UTC** switches every time in the card, including the timeline. **24h /
  12h** switches `15:00` to `3:00 PM`. Both choices are remembered in
  `NSUserDefaults` (`Zone`, `Clock12`).
- The big number is the time left in the current window; under it is the day's
  timeline with a "now" marker.
- **Price windows** lists the current window and the next three; **Paying now**
  shows the three rates for each model and what they become at the flip.
- **Notify me when prices switch** (remembered under `Notify`) raises a macOS
  notification, at most once per flip.
- **Open pricing page** opens DeepSeek's pricing docs; the octocat button opens
  the repository. The tiny pill in the second header row shows the version and
  is also the manual update button; the app also checks once a day in the
  background and relaunches into a newer release by itself. **Start at login**
  toggles the LaunchAgent. **Quit** stops the clock.

## Performance

The app is built for a steady zero-work idle footprint:

- No webview, no Electron, no polling loop. One adaptive one-shot `NSTimer`
  refreshes the menu bar icon and tooltip at most every 20 s (or 50 ms after a
  price flip); the 1 s `NSTimer` exists only while the card is open and is
  invalidated on hide. A closed card does no drawing at all.
- The whale mask (`macos/rust/assets/deepseek-36.mask`, 1.3 KB) is included at
  compile time and tinted only when the price state, theme or appearance changes,
  not every timer tick.
- Fonts and pill widths are created once on the main thread and reused. The
  card layout is cached until the wrapped next-rates line changes, so a normal
  one-second repaint does no text measurement. The card is native vector AppKit
  drawing (`NSBezierPath` + `NSString` drawing), Retina-aware via the system
  backing scale.
- Pricing rules are plain integer math (the shared GNOME/Windows table, copied
  under `macos/rust/src/pricing.rs`). The card model is pure Rust and tested
  without AppKit; `now` is read once per refresh.
- Release profile: `opt-level = 3`, `lto = true`, `codegen-units = 1`,
  `panic = "abort"`, `strip = true`.

The `--bench` mode (built with the `bench` feature) times the per-tick model
build and text layout. The macOS workflow runs 500 iterations and fails above an
average of 5 ms, far below the one-second repaint interval:

```bash
cargo build --release --manifest-path macos/rust/Cargo.toml --features bench
./macos/rust/target/release/deepseek-price-clock --bench 500
# iterations 500
# mean 123456 ns   p50 ...   p95 ...   p99 ...   max ...
```

## Tests

Pricing and card-model tests are pure Rust and run on any platform:

```bash
cargo test --manifest-path macos/rust/Cargo.toml --lib
```

They cover the same boundary instants, weekend/holiday rules, 17,520-hour
invariant sweep, timeline segments, window list and countdown formatting as the
other platforms, plus the macOS model's Local/UTC, GMT offset and 12/24-hour
label behaviour.

The macOS workflow (`.github/workflows/macos.yml`) runs those tests, builds and
runs the benchmark gate, builds the universal app bundle, verifies both
architectures and `Info.plist`, uploads the artifact, and attaches it to a
published GitHub release.

## Pricing rules

The same rules as the GNOME extension and the Windows clock, ported from
[deepakness/deepseek-price-clock](https://github.com/deepakness/deepseek-price-clock):

- Peak windows are 01:00–04:00 and 06:00–10:00 UTC; everything else is off-peak.
- Since 2026-08-22 16:00 UTC, weekends and Chinese public holidays are off-peak
  all day.
- Beijing time decides weekends/holidays; switch times are UTC.
- Add the next year's State Council holiday dates to `HOLIDAYS`/`HOLIDAY_DAYS`
  in `macos/rust/src/pricing.rs` (and the other copies).

## Files

| File | What it is |
| --- | --- |
| `rust/Cargo.toml` | The macOS crate (macOS-only dependencies gated by target) |
| `rust/src/main.rs` | Entry point, CLI flags (`--version`, `--bench`) |
| `rust/src/macos.rs` | Menu bar item, popup window, timers, settings, LaunchAgent, notifications |
| `rust/src/draw.rs` | AppKit card view, layout, hit areas, light/dark palettes |
| `rust/src/model.rs` | Platform-neutral card model and formatting |
| `rust/src/pricing.rs` | Pricing rules (same table and tests as the other apps) |
| `rust/src/update.rs` | Release-tag parsing, version comparison and update scheduling |
| `rust/src/lib.rs` | Library exports for tests |
| `rust/assets/` | Generated: whale masks, GitHub PNGs, app icon |
| `tools/make-icons.py` | Rasterises the SVGs in `../assets/` into `rust/assets/` (standard library only) |
| `build-app.sh` | Builds the universal `.app` bundle and zip |
| `install.sh` | Downloads and installs the latest release to `~/Applications` |
| `README.md` | This file |

## Credits

Pricing logic and the peak/off-peak rules come from
[deepakness/deepseek-price-clock](https://github.com/deepakness/deepseek-price-clock),
MIT (c) 2026 deepakness. This is an independent macOS port, not affiliated with
DeepSeek.

## License

MIT, see [LICENSE](../LICENSE).
