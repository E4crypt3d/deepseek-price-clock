/* DeepSeek Price Clock: GNOME Shell top-bar indicator.
 *
 * Logic by deepakness (https://github.com/deepakness/deepseek-price-clock,
 * MIT); this file is the GNOME Shell port of his extension.
 * Panel shows the DeepSeek whale and a countdown, green for off-peak (half price)
 * and red for peak. Click for the countdown, 24-hour timeline, upcoming
 * windows and current rates, plus links to DeepSeek's pricing page and to the
 * project's GitHub.
 */

import GLib from 'gi://GLib';
import Gio from 'gi://Gio';
import St from 'gi://St';
import Clutter from 'gi://Clutter';
import Soup from 'gi://Soup?version=3.0';

import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as PanelMenu from 'resource:///org/gnome/shell/ui/panelMenu.js';
import * as PopupMenu from 'resource:///org/gnome/shell/ui/popupMenu.js';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';

import {
    MODELS,
    SWITCH_MINUTES,
    currentWindow,
    currentWindowStart,
    displaySegments,
    refreshDelayMs,
    windowList,
} from './price.js';
import {
    RELEASES_API,
    UPDATE_CHECK_INTERVAL_SECS,
    bundleUrl,
    isNewer,
    releaseTag,
} from './update.js';

// A flip older than this when the shell notices it (laptop asleep) is skipped
// rather than announced late.
const NOTIFY_GRACE_MS = 5 * 60000;
// DeepSeek's own pricing docs — the same page the Windows build opens.
const RATES_URL = 'https://api-docs.deepseek.com/quick_start/pricing';
// The project's home — the same page the Windows card opens.
const GITHUB_URL = 'https://github.com/E4crypt3d';

// The panel icon: the DeepSeek whale (assets/deepseek_logo.svg holds the same
// artwork as a file, and the Windows tray rasterises the same path). Kept as
// path data so the shell can tint it without shipping one SVG per colour; the
// icons are built once per variant and then only swapped by reference, so the
// per-second tick allocates nothing.
//
// The mark's own box is 23.16 x 17.04: wider than it is tall.
const WHALE_WIDTH = 23.16;
const WHALE_HEIGHT = 17.04;
const WHALE_PATH = 'M22.9168 1.43018C22.6713 1.31018 22.5658 1.53918 22.4223 1.65519C22.3733 1.69269 22.3318 1.74169 22.2903 1.78669C21.9317 2.1697 21.5127 2.42121 20.9657 2.39121C20.1657 2.34621 19.4827 2.59771 18.8787 3.20973C18.7502 2.45521 18.3236 2.0047 17.6746 1.71569C17.3351 1.56568 16.9916 1.41518 16.7536 1.08867C16.5876 0.856163 16.5421 0.597155 16.4591 0.341647C16.4061 0.187643 16.3536 0.0301382 16.1761 0.00363739C15.9836 -0.0263635 15.9081 0.135141 15.8326 0.270145C15.5306 0.822162 15.4136 1.43018 15.4251 2.0462C15.4516 3.43174 16.0366 4.53527 17.1991 5.3203C17.3311 5.4103 17.3651 5.5003 17.3236 5.63181C17.2441 5.90231 17.1501 6.16482 17.0671 6.43533C17.0141 6.60784 16.9351 6.64584 16.7501 6.57033C16.1121 6.30383 15.5611 5.90931 15.074 5.4328C14.2475 4.63328 13.5 3.75075 12.568 3.05973C12.349 2.89822 12.13 2.74822 11.9034 2.60522C10.9524 1.68169 12.028 0.923165 12.277 0.833162C12.5375 0.739159 12.3675 0.41615 11.5259 0.42015C10.6844 0.42365 9.91439 0.705658 8.93286 1.08117C8.78935 1.13767 8.63835 1.17867 8.48384 1.21267C7.59332 1.04367 6.66829 1.00617 5.70226 1.11517C3.88321 1.31768 2.43016 2.1777 1.36213 3.64575C0.0790928 5.4103 -0.222916 7.41536 0.146595 9.50642C0.535106 11.7105 1.66014 13.535 3.38869 14.9616C5.18125 16.4406 7.24581 17.1657 9.60138 17.0266C11.0319 16.9441 12.6245 16.7526 14.421 15.2321C14.874 15.4576 15.3496 15.5476 16.1381 15.6151C16.7456 15.6716 17.3306 15.5851 17.7836 15.4911C18.4931 15.3411 18.4441 14.6841 18.1876 14.5636C16.1081 13.595 16.5646 13.9891 16.1496 13.67C17.2061 12.42 18.8202 10.1979 19.3182 7.17235C19.3672 6.83834 19.4297 6.36783 19.4222 6.09732C19.4182 5.93231 19.4562 5.86831 19.6447 5.84931C20.1657 5.78931 20.6712 5.64681 21.1357 5.3913C22.4833 4.65528 23.0268 3.44624 23.1548 1.9972C23.1738 1.77569 23.1508 1.54668 22.9168 1.43018ZM11.1749 14.4736C9.15936 12.889 8.18184 12.3675 7.77832 12.39C7.40081 12.4125 7.46881 12.8445 7.55182 13.126C7.63882 13.404 7.75182 13.5955 7.91033 13.8396C8.01983 14.0011 8.09533 14.2411 7.80083 14.4216C7.15181 14.8231 6.02327 14.2866 5.97027 14.2601C4.65673 13.4865 3.5587 12.4655 2.78467 11.069C2.03715 9.72493 1.60314 8.28289 1.53164 6.74384C1.51264 6.37233 1.62214 6.24082 1.99215 6.17332C2.47916 6.08332 2.98118 6.06432 3.46769 6.13582C5.52476 6.43633 7.27581 7.35586 8.74385 8.8129C9.58188 9.64243 10.2159 10.634 10.8689 11.6025C11.5634 12.631 12.3105 13.611 13.262 14.4146C13.598 14.6961 13.866 14.9101 14.1225 15.0681C13.349 15.1546 12.058 15.1731 11.1749 14.4746L11.1749 14.4736ZM12.141 8.25988C12.141 8.09488 12.273 7.96338 12.439 7.96338C12.4765 7.96338 12.5105 7.97088 12.541 7.98188C12.5825 7.99688 12.6205 8.01938 12.6505 8.05338C12.7035 8.10588 12.7335 8.18088 12.7335 8.25988C12.7335 8.42489 12.6015 8.55639 12.4355 8.55639C12.2695 8.55639 12.141 8.42489 12.141 8.25988ZM15.1415 9.79893C14.949 9.87793 14.7565 9.94544 14.5715 9.95294C14.2845 9.96794 13.9715 9.85143 13.8015 9.70893C13.5375 9.48742 13.3485 9.36342 13.2695 8.97691C13.2355 8.8119 13.2545 8.55639 13.2845 8.40989C13.3525 8.09438 13.277 7.89187 13.0545 7.70787C12.8735 7.55786 12.643 7.51636 12.39 7.51636C12.2955 7.51636 12.209 7.47486 12.1445 7.44136C12.039 7.38886 11.9519 7.25735 12.035 7.09585C12.0615 7.04335 12.19 6.91584 12.22 6.89334C12.5635 6.69784 12.9595 6.76184 13.326 6.90834C13.6655 7.04735 13.9225 7.30236 14.292 7.66287C14.6695 8.09838 14.7375 8.21838 14.9525 8.54539C15.1225 8.8009 15.277 9.06341 15.3831 9.36392C15.4471 9.55142 15.3641 9.70493 15.1415 9.79893Z';

// The GitHub mark (assets/github_logo.svg holds the same artwork as a file),
// drawn in the menu next to its link. Two baked tints: the shell's dark and
// light menu foregrounds, so it matches the row's text on either theme.
const GITHUB_SIZE = 24;
const GITHUB_PATH = 'M12 2C6.477 2 2 6.484 2 12.017c0 4.425 2.865 8.18 6.839 9.504.5.092.682-.217.682-.483 0-.237-.008-.868-.013-1.703-2.782.605-3.369-1.343-3.369-1.343-.454-1.158-1.11-1.466-1.11-1.466-.908-.62.069-.608.069-.608 1.003.07 1.53 1.032 1.53 1.032.892 1.53 2.341 1.088 2.91.832.092-.647.35-1.088.636-1.338-2.22-.253-4.555-1.113-4.555-4.951 0-1.093.39-1.988 1.029-2.688-.103-.253-.446-1.272.098-2.65 0 0 .84-.27 2.75 1.026A9.564 9.564 0 0112 6.844c.85.004 1.705.115 2.504.337 1.909-1.296 2.747-1.027 2.747-1.027.546 1.379.202 2.398.1 2.651.64.7 1.028 1.595 1.028 2.688 0 3.848-2.339 4.695-4.566 4.943.359.309.678.92.678 1.855 0 1.338-.012 2.419-.012 2.747 0 .268.18.58.688.482A10.019 10.019 0 0022 12.017C22 6.484 17.522 2 12 2z';

// Panel-icon tints, mirroring .dsc-panel-off/.dsc-panel-peak and their
// .dsc-light overrides in stylesheet.css: green off-peak, red peak.
const PANEL_TINTS = {
    dark: {off: '#57e389', peak: '#ff7b72'},
    light: {off: '#1a7f37', peak: '#cf222e'},
};
const MENU_TINTS = {dark: '#e6e6e6', light: '#1c1c1c'};

// Wrap one path in a complete SVG document and hand it to the shell as an
// icon. St renders it through the texture cache at whatever icon-size the
// theme asks for, so the artwork stays vector-crisp at any panel height,
// font scale or HiDPI factor — there is no bitmap of a fixed size anywhere.
// GBytesIcon keeps the bytes with the icon, so the cache can tell the four
// panel variants apart without hashing the path data every frame.
//
// The document is always square, with the artwork centred in it: St draws a
// gicon into a square box and does not letterbox it, so a viewBox that is
// wider than it is tall gets stretched to fill that square — which is what
// left the whale looking squashed in the top bar. In a square document St's
// one scale factor is uniform and the mark keeps its real proportions.
function svgIcon(pathData, width, height, fill) {
    const side = Math.max(width, height);
    const dx = (side - width) / 2;
    const dy = (side - height) / 2;
    const offset = dx || dy ? ` transform="translate(${dx} ${dy})"` : '';
    const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${side} ${side}">`
        + `<path d="${pathData}" fill="${fill}"${offset}/></svg>`;
    return new Gio.BytesIcon({bytes: new GLib.Bytes(new TextEncoder().encode(svg))});
}

// Only touch a style class when it actually changes. Every add/remove makes
// St recompute the style, and the tick used to do five of them per row per
// second whether or not the value had moved.
function setClass(actor, name, on) {
    const has = actor.has_style_class_name(name);
    if (on && !has)
        actor.add_style_class_name(name);
    else if (!on && has)
        actor.remove_style_class_name(name);
}

// Avoid touching a label when its text did not change: setting the same
// string still makes St re-run layout in some shell versions.
function setText(actor, text) {
    if (actor.text !== text)
        actor.text = text;
}

function pad(n) {
    return String(n).padStart(2, '0');
}

function clock(totalSeconds) {
    const sec = Math.max(0, Math.floor(totalSeconds));
    const h = Math.floor(sec / 3600);
    const m = Math.floor((sec % 3600) / 60);
    const s = sec % 60;
    return `${h}:${pad(m)}:${pad(s)}`;
}

// Panel form: h:mm far out, m:ss inside the last hour.
function shortClock(ms) {
    const sec = Math.max(0, Math.floor(ms / 1000));
    const h = Math.floor(sec / 3600);
    if (h)
        return `${h}:${pad(Math.floor((sec % 3600) / 60))}`;
    return `${pad(Math.floor(sec / 60))}:${pad(sec % 60)}`;
}

function awayLabel(ms) {
    const mins = Math.max(0, Math.floor(ms / 60000));
    const hours = Math.floor(mins / 60);
    return hours ? `${hours}h ${mins % 60}m` : `${mins}m`;
}

function durationLabel(ms) {
    const mins = Math.max(0, Math.round(ms / 60000));
    const hours = Math.floor(mins / 60);
    const rest = mins % 60;
    if (!hours)
        return `${rest}m`;
    return rest ? `${hours}h ${rest}m` : `${hours}h`;
}

// 24-hour ("15:00") or 12-hour ("3:00 PM"), from the menu's own toggle rather
// than the locale, so the two builds read the same way.
function clockFormat(date, utc, twelve) {
    const secs = Math.floor(date.getTime() / 1000);
    const dt = utc
        ? GLib.DateTime.new_from_unix_utc(secs)
        : GLib.DateTime.new_from_unix_local(secs);
    return twelve
        ? dt.format('%I:%M %p').replace(/^0/, '')
        : dt.format('%H:%M');
}

function timeLabel(date, utc, twelve) {
    return clockFormat(date, utc, twelve);
}

function dayTimeLabel(date, utc, twelve) {
    const secs = Math.floor(date.getTime() / 1000);
    const dt = utc
        ? GLib.DateTime.new_from_unix_utc(secs)
        : GLib.DateTime.new_from_unix_local(secs);
    const weekday = dt.format('%a');
    return `${weekday} ${clockFormat(date, utc, twelve)}`;
}

function sameDay(a, b, utc) {
    const key = d => {
        const secs = Math.floor(d.getTime() / 1000);
        return (utc ? GLib.DateTime.new_from_unix_utc(secs)
            : GLib.DateTime.new_from_unix_local(secs)).format('%Y-%m-%d');
    };
    return key(a) === key(b);
}

// "Sat 04:00" when the flip crosses midnight, plain time otherwise.
function flipLabel(date, from, utc, twelve) {
    return sameDay(date, from, utc)
        ? timeLabel(date, utc, twelve)
        : dayTimeLabel(date, utc, twelve);
}

export default class DeepSeekPriceClockExtension extends Extension {
    enable() {
        this._settings = this.getSettings();
        this._zone = this._settings.get_string('timezone') === 'utc' ? 'utc' : 'local';
        this._twelve = this._settings.get_string('time-format') === '12h';
        this._lastKind = this._settings.get_string('last-kind');
        this._timeoutId = null;
        this._windowRows = [];
        this._windowsKey = null;
        this._version = this.metadata['version-name'] ?? '0.0.0';
        this._updateBusy = false;
        this._updateManual = false;
        this._updateTimerId = null;
        this._updateGeneration = (this._updateGeneration ?? 0) + 1;
        this._installedVersion = null;

        this._button = new PanelMenu.Button(0.0, 'DeepSeek Price Clock', false);
        this._light = false;
        this._buildPanel();
        this._buildMenu();
        this._applyThemeVariant();
        Main.panel.addToStatusArea(this.uuid, this._button, 0, 'right');

        // Follow the shell between dark and light as the user flips it.
        this._stSettings = St.Settings.get();
        this._schemeSignals = [
            this._stSettings.connect('notify::color-scheme',
                () => this._applyThemeVariant()),
        ];
        // `shell-color-scheme` only exists on newer shells, so probe it.
        try {
            this._schemeSignals.push(this._stSettings.connect(
                'notify::shell-color-scheme', () => this._applyThemeVariant()));
        } catch {
            // Older GNOME: color-scheme is the only signal that matters.
        }

        this._tick();

        // Check for a newer release once a day in the background; a manual
        // click on the version button checks immediately.
        this._scheduleUpdateCheck();
    }

    disable() {
        this._updateGeneration = (this._updateGeneration ?? 0) + 1;
        if (this._updateTimerId) {
            GLib.source_remove(this._updateTimerId);
            this._updateTimerId = null;
        }
        this._updateButton = null;
        this._updateLabel = null;
        this._updateBusy = false;
        this._updateManual = false;
        if (this._schemeSignals && this._stSettings) {
            for (const id of this._schemeSignals)
                this._stSettings.disconnect(id);
        }
        this._schemeSignals = null;
        this._stSettings = null;

        if (this._timeoutId) {
            GLib.source_remove(this._timeoutId);
            this._timeoutId = null;
        }
        this._button?.destroy();
        this._button = null;
        this._windowRows = [];
        this._windowsKey = null;
        this._settings = null;
    }

    get _utc() {
        return this._zone === 'utc';
    }

    get _offsetMinutes() {
        return this._utc ? 0 : -new Date().getTimezoneOffset();
    }

    _buildPanel() {
        // One box, so the button still lays out a single child exactly as it
        // did with the old emoji-and-countdown label.
        this._panelBox = new St.BoxLayout({
            style_class: 'dsc-panel-box',
            y_align: Clutter.ActorAlign.CENTER,
        });
        // The whale is tinted green or red like the countdown next to it. All
        // four state/theme variants are built once, here; afterwards the tick
        // only swaps the gicon reference, which is a pointer write.
        this._panelIcons = {};
        for (const [variant, tints] of Object.entries(PANEL_TINTS)) {
            for (const [kind, fill] of Object.entries(tints))
                this._panelIcons[`${kind}:${variant}`] = svgIcon(WHALE_PATH, WHALE_WIDTH, WHALE_HEIGHT, fill);
        }
        this._panelKind = null;
        this._panelVariant = null;
        this._panelIcon = new St.Icon({
            style_class: 'dsc-panel-icon',
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._panelLabel = new St.Label({
            style_class: 'dsc-panel-label',
            y_align: Clutter.ActorAlign.CENTER,
            text: '–:––',
        });
        this._panelBox.add_child(this._panelIcon);
        this._panelBox.add_child(this._panelLabel);
        this._button.add_child(this._panelBox);
    }

    _buildMenu() {
        this._menuOpen = false;
        this._button.menu.connect('open-state-changed', (_menu, open) => {
            this._menuOpen = open;
            // Refresh on open so the first frame shown is current; on close,
            // reschedule immediately so the timer stops ticking at 1 Hz.
            this._tick();
        });

        this._buildHeader();
        this._buildHero();
        this._buildTimeline();
        this._buildWindows();
        this._buildRates();

        this._button.menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());

        this._notifyItem = new PopupMenu.PopupSwitchMenuItem(
            'Notify me when the price flips',
            this._settings.get_boolean('notify')
        );
        this._notifyItem.connect('toggled', (_item, state) => {
            this._settings.set_boolean('notify', state);
        });
        this._button.menu.addMenuItem(this._notifyItem);

        const link = new PopupMenu.PopupMenuItem('DeepSeek pricing ↗');
        link.connect('activate', () => {
            Gio.AppInfo.launch_default_for_uri(RATES_URL, null);
        });
        this._button.menu.addMenuItem(link);

        // The project's home, with the GitHub mark next to it, and the tiny
        // version + update-check button sharing the same row so neither takes
        // a line of its own. The icon is baked in the two menu foregrounds
        // once, here, and swapped once per theme flip — never rebuilt per tick.
        this._githubIcons = {
            dark: svgIcon(GITHUB_PATH, GITHUB_SIZE, GITHUB_SIZE, MENU_TINTS.dark),
            light: svgIcon(GITHUB_PATH, GITHUB_SIZE, GITHUB_SIZE, MENU_TINTS.light),
        };
        const links = new PopupMenu.PopupBaseMenuItem({
            reactive: false,
            can_focus: false,
            style_class: 'dsc-item',
        });
        const linksRow = new St.BoxLayout({x_expand: true, style_class: 'dsc-links-row'});

        const github = new St.Button({style_class: 'dsc-link-btn', can_focus: true});
        const githubContent = new St.BoxLayout({
            style_class: 'dsc-link-content',
            y_align: Clutter.ActorAlign.CENTER,
        });
        const githubIcon = new St.Icon({
            gicon: this._githubIcons.dark,
            style_class: 'dsc-github-icon',
            y_align: Clutter.ActorAlign.CENTER,
        });
        githubContent.add_child(githubIcon);
        githubContent.add_child(new St.Label({
            text: 'GitHub ↗',
            style_class: 'dsc-link-label',
            y_align: Clutter.ActorAlign.CENTER,
        }));
        github.set_child(githubContent);
        github.connect('clicked', () => {
            Gio.AppInfo.launch_default_for_uri(GITHUB_URL, null);
        });
        linksRow.add_child(github);
        linksRow.add_child(new St.Widget({x_expand: true}));

        const updateLabel = new St.Label({
            text: this._idleUpdateText(),
            style_class: 'dsc-update-label',
            y_align: Clutter.ActorAlign.CENTER,
        });
        const update = new St.Button({
            style_class: 'dsc-update-btn',
            can_focus: true,
        });
        update.set_child(updateLabel);
        update.connect('clicked', () => this._checkForUpdates(false));
        linksRow.add_child(update);
        links.add_child(linksRow);
        this._button.menu.addMenuItem(links);

        this._githubIcon = githubIcon;
        this._updateButton = update;
        this._updateLabel = updateLabel;
    }

    _idleUpdateText() {
        return `v${this._version} ↻`;
    }

    _setUpdateStatus(text) {
        if (this._updateLabel)
            setText(this._updateLabel, text);
    }

    _saveLastUpdateCheck() {
        try {
            this._settings?.set_int64('last-update-check', Math.floor(Date.now() / 1000));
        } catch {
            // Settings may already be gone if the extension was disabled mid-check.
        }
    }

    _scheduleUpdateCheck() {
        if (this._updateTimerId) {
            GLib.source_remove(this._updateTimerId);
            this._updateTimerId = null;
        }
        if (!this._button || !this._settings)
            return;
        let last = 0;
        try {
            last = this._settings.get_int64('last-update-check');
        } catch {
            last = 0;
        }
        const now = Math.floor(Date.now() / 1000);
        const interval = UPDATE_CHECK_INTERVAL_SECS;
        let delay;
        if (last <= 0 || last > now + 300 || now - last >= interval)
            delay = 5;
        else
            delay = Math.max(5, last + interval - now);
        this._updateTimerId = GLib.timeout_add(GLib.PRIORITY_DEFAULT, delay, () => {
            this._updateTimerId = null;
            if (this._button && !this._updateBusy)
                this._checkForUpdates(true);
            return GLib.SOURCE_REMOVE;
        });
    }

    _checkForUpdates(auto) {
        if (!this._button)
            return;
        if (this._updateBusy) {
            if (!auto) {
                this._updateManual = true;
                if (this._updateLabel?.text === this._idleUpdateText())
                    this._setUpdateStatus(`v${this._version} · Checking…`);
            }
            return;
        }
        this._updateBusy = true;
        this._updateManual = !auto;
        const generation = this._updateGeneration;
        const current = () => !!this._button && this._updateGeneration === generation;
        if (!auto)
            this._setUpdateStatus(`v${this._version} · Checking…`);
        let message;
        try {
            message = Soup.Message.new('GET', RELEASES_API);
        } catch {
            message = null;
        }
        if (!message) {
            this._finishUpdate(auto, 'failed');
            return;
        }
        message.request_headers.append('User-Agent', `DeepSeekPriceClock/${this._version}`);
        message.request_headers.append('Accept', 'application/vnd.github+json');
        const session = new Soup.Session({timeout: 20});
        session.send_and_read_async(message, GLib.PRIORITY_DEFAULT, null, (_sess, res) => {
            let tag = null;
            try {
                if (current() && message.get_status() === Soup.Status.OK) {
                    const bytes = session.send_and_read_finish(res);
                    if (bytes.get_size() <= 1_000_000)
                        tag = releaseTag(new TextDecoder().decode(bytes.get_data()));
                }
            } catch {
                // Reported below as a failed check.
            }
            if (!current())
                return;
            if (!tag) {
                this._finishUpdate(auto, 'failed');
                return;
            }
            const next = tag.replace(/^v/i, '');
            if (this._installedVersion && tag === this._installedVersion) {
                this._finishUpdate(auto, 'installed', next);
                return;
            }
            if (!isNewer(tag, this._version)) {
                this._finishUpdate(auto, 'uptodate');
                return;
            }
            this._downloadUpdate(tag, auto, generation);
        });
    }

    _downloadUpdate(tag, auto, generation) {
        const next = tag.replace(/^v/i, '');
        const current = () => !!this._button && this._updateGeneration === generation;
        if (!current())
            return;
        this._setUpdateStatus(`v${this._version} → v${next}…`);
        let message;
        try {
            message = Soup.Message.new('GET', bundleUrl(tag));
        } catch {
            message = null;
        }
        if (!message) {
            this._finishUpdate(auto, 'failed');
            return;
        }
        message.request_headers.append('User-Agent', `DeepSeekPriceClock/${this._version}`);
        const session = new Soup.Session({timeout: 120});
        session.send_and_read_async(message, GLib.PRIORITY_DEFAULT, null, (_sess, res) => {
            let bytes = null;
            try {
                if (current() && message.get_status() === Soup.Status.OK) {
                    const got = session.send_and_read_finish(res);
                    if (got.get_size() >= 1024 && got.get_size() <= 32 * 1024 * 1024)
                        bytes = got;
                }
            } catch {
                // Reported below as a failed check.
            }
            if (!current())
                return;
            if (!bytes) {
                this._finishUpdate(auto, 'failed');
                return;
            }

            let tmpDir = null;
            let zipPath = null;
            try {
                tmpDir = GLib.dir_make_tmp('dsc-update-XXXXXX');
                zipPath = GLib.build_filenamev([tmpDir, 'bundle.zip']);
                if (!GLib.file_set_contents(zipPath, bytes.get_data()))
                    throw new Error('could not write update bundle');
                const proc = Gio.Subprocess.new(
                    ['gnome-extensions', 'install', '--force', zipPath],
                    Gio.SubprocessFlags.NONE
                );
                proc.wait_check_async(null, (subprocess, result) => {
                    let ok = false;
                    try {
                        ok = subprocess.wait_check_finish(result);
                    } catch {
                        ok = false;
                    }
                    this._cleanupUpdateTemp(tmpDir, zipPath);
                    if (!current())
                        return;
                    this._finishUpdate(auto, ok ? 'installed' : 'failed', next);
                });
            } catch {
                this._cleanupUpdateTemp(tmpDir, zipPath);
                if (current())
                    this._finishUpdate(auto, 'failed');
            }
        });
    }

    _cleanupUpdateTemp(dir, file) {
        if (file) {
            try {
                Gio.File.new_for_path(file).delete(null);
            } catch {
                // Best effort: the temp directory is in /tmp.
            }
        }
        if (dir) {
            try {
                Gio.File.new_for_path(dir).delete(null);
            } catch {
                // Best effort: the shell's temp cleaner removes it later.
            }
        }
    }

    _finishUpdate(auto, outcome, version) {
        this._updateBusy = false;
        const manual = this._updateManual;
        this._updateManual = false;
        this._saveLastUpdateCheck();
        if (!this._button)
            return;
        if (outcome === 'installed') {
            this._installedVersion = version;
            this._setUpdateStatus(`v${this._version} → v${version}`);
            if (this._updateTimerId) {
                GLib.source_remove(this._updateTimerId);
                this._updateTimerId = null;
            }
            return;
        }
        if (outcome === 'uptodate')
            this._setUpdateStatus(manual ? `v${this._version} · Up to date` : this._idleUpdateText());
        else
            this._setUpdateStatus(manual ? `v${this._version} · Check failed` : this._idleUpdateText());
        this._scheduleUpdateCheck();
    }

    // A non-reactive menu item with a vertical box we can fill with widgets.
    _section(styleClass) {
        const item = new PopupMenu.PopupBaseMenuItem({
            reactive: false,
            can_focus: false,
            style_class: 'dsc-item',
        });
        const box = new St.BoxLayout({
            vertical: true,
            x_expand: true,
            style_class: styleClass,
        });
        item.add_child(box);
        this._button.menu.addMenuItem(item);
        return box;
    }

    _buildHeader() {
        const box = this._section('dsc-header');
        const row = new St.BoxLayout({x_expand: true, style_class: 'dsc-header-row'});

        const title = new St.Label({
            text: 'DeepSeek Price Clock',
            style_class: 'dsc-title',
            x_expand: true,
            y_align: Clutter.ActorAlign.CENTER,
        });
        row.add_child(title);

        const toggles = new St.BoxLayout({style_class: 'dsc-toggle-group'});
        this._zoneButtons = {};
        for (const [zone, label] of [['local', 'Local'], ['utc', 'UTC']]) {
            const btn = new St.Button({
                label,
                style_class: 'dsc-toggle',
                can_focus: true,
            });
            btn.connect('clicked', () => this._setZone(zone));
            toggles.add_child(btn);
            this._zoneButtons[zone] = btn;
        }
        row.add_child(toggles);
        box.add_child(row);

        // Zone caption on the left, clock format on the right: the header row
        // above is already carrying the title and the Local/UTC pills.
        const subRow = new St.BoxLayout({x_expand: true, style_class: 'dsc-header-row'});
        this._zoneLabel = new St.Label({
            style_class: 'dsc-zone',
            x_expand: true,
            y_align: Clutter.ActorAlign.CENTER,
        });
        subRow.add_child(this._zoneLabel);

        const formats = new St.BoxLayout({style_class: 'dsc-toggle-group'});
        this._formatButtons = {};
        for (const [format, label] of [['24h', '24h'], ['12h', '12h']]) {
            const btn = new St.Button({
                label,
                style_class: 'dsc-toggle',
                can_focus: true,
            });
            btn.connect('clicked', () => this._setTimeFormat(format));
            formats.add_child(btn);
            this._formatButtons[format] = btn;
        }
        subRow.add_child(formats);
        box.add_child(subRow);

        this._refreshZone();
    }

    _buildHero() {
        const box = this._section('dsc-hero');

        const badge = new St.BoxLayout({
            style_class: 'dsc-badge',
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._dot = new St.Widget({
            style_class: 'dsc-dot',
            y_align: Clutter.ActorAlign.CENTER,
        });
        badge.add_child(this._dot);
        this._badgeLabel = new St.Label({
            style_class: 'dsc-badge-text',
            y_align: Clutter.ActorAlign.CENTER,
        });
        badge.add_child(this._badgeLabel);
        box.add_child(badge);

        this._countLabel = new St.Label({style_class: 'dsc-count'});
        box.add_child(this._countLabel);

        this._untilLabel = new St.Label({style_class: 'dsc-until'});
        box.add_child(this._untilLabel);
    }

    _buildTimeline() {
        const box = this._section('dsc-timeline-box');

        this._area = new St.DrawingArea({
            style_class: 'dsc-track',
            x_expand: true,
        });
        this._area.connect('repaint', () => this._drawTimeline());
        box.add_child(this._area);

        const ticks = new St.BoxLayout({style_class: 'dsc-ticks', x_expand: true});
        const marks = ['00', '06', '12', '18', '24'];
        marks.forEach((mark, i) => {
            const label = new St.Label({
                text: mark,
                style_class: 'dsc-tick',
                x_expand: true,
            });
            if (i === 0)
                label.x_align = Clutter.ActorAlign.START;
            else if (i === marks.length - 1)
                label.x_align = Clutter.ActorAlign.END;
            else
                label.x_align = Clutter.ActorAlign.CENTER;
            ticks.add_child(label);
        });
        box.add_child(ticks);
    }

    _buildWindows() {
        const box = this._section('dsc-windows');
        this._windowsCaption = new St.Label({style_class: 'dsc-caption'});
        box.add_child(this._windowsCaption);

        for (let i = 0; i < SWITCH_MINUTES.length; i++) {
            const row = new St.BoxLayout({x_expand: true, style_class: 'dsc-window-row'});
            const kind = new St.Label({text: '…', style_class: 'dsc-win-kind'});
            const range = new St.Label({text: '…', style_class: 'dsc-win-range', x_expand: true});
            const meta = new St.Label({text: '', style_class: 'dsc-win-meta'});
            row.add_child(kind);
            row.add_child(range);
            row.add_child(meta);
            box.add_child(row);
            this._windowRows.push({row, kind, range, meta});
        }
    }

    _buildRates() {
        const box = this._section('dsc-rates');

        const head = new St.BoxLayout({x_expand: true, style_class: 'dsc-rates-head'});
        this._ratesLabel = new St.Label({style_class: 'dsc-caption', x_expand: true});
        head.add_child(this._ratesLabel);
        head.add_child(new St.Label({text: 'per 1M tokens', style_class: 'dsc-caption'}));
        box.add_child(head);

        this._rateAmounts = [];
        for (const model of MODELS) {
            const row = new St.BoxLayout({x_expand: true, style_class: 'dsc-rate-row'});
            row.add_child(new St.Label({text: model.name, style_class: 'dsc-rate-name', x_expand: true}));
            const amounts = [];
            for (let i = 0; i < 3; i++) {
                const amt = new St.Label({text: '…', style_class: 'dsc-amt'});
                row.add_child(amt);
                amounts.push(amt);
            }
            box.add_child(row);
            this._rateAmounts.push({model, amounts});
        }

        this._nextRatesLabel = new St.Label({style_class: 'dsc-next-rates'});
        box.add_child(this._nextRatesLabel);
    }

    _refreshZone() {
        this._zoneLabel.text = this._utc
            ? 'UTC · all windows in UTC'
            : `Local time · GMT${this._offsetMinutes >= 0 ? '+' : '−'}${this._offsetString()}`;

        for (const [zone, btn] of Object.entries(this._zoneButtons))
            setClass(btn, 'dsc-toggle-active', zone === this._zone);

        for (const [format, btn] of Object.entries(this._formatButtons))
            setClass(btn, 'dsc-toggle-active', (format === '12h') === this._twelve);
    }

    _offsetString() {
        const abs = Math.abs(this._offsetMinutes);
        const hours = Math.floor(abs / 60);
        const minutes = abs % 60;
        return `${hours}${minutes ? `:${pad(minutes)}` : ''}`;
    }

    // Text and panel colors in stylesheet.css are tuned for the dark shell; the
    // `dsc-light` class swaps in the light palette when the shell is light.
    _applyThemeVariant() {
        if (!this._button)
            return;
        this._light = Main.getStyleVariant() === 'light';
        const actors = [this._button, this._button.menu?.actor];
        for (const actor of actors.filter(a => a))
            setClass(actor, 'dsc-light', this._light);
        if (this._githubIcons)
            this._githubIcon.gicon = this._githubIcons[this._light ? 'light' : 'dark'];
        this._area?.queue_repaint();
        // Re-run the panel update so the whale and the countdown re-tint in the
        // same frame the shell flips its scheme, not a second later.
        this._tick();
    }

    _setZone(zone) {
        if (zone === this._zone)
            return;
        this._zone = zone;
        this._settings.set_string('timezone', zone);
        this._refreshZone();
        this._area.queue_repaint();
        this._tick();
    }

    _setTimeFormat(format) {
        const twelve = format === '12h';
        if (twelve === this._twelve)
            return;
        this._twelve = twelve;
        this._settings.set_string('time-format', twelve ? '12h' : '24h');
        this._refreshZone();
        this._tick();
    }

    _tick() {
        if (!this._button)
            return;

        const now = new Date();
        const nowMs = now.getTime();
        const win = currentWindow(now);
        const peak = win.kind === 'peak';
        const remaining = win.end.getTime() - nowMs;

        this._updateNotifications(now, win);

        // Panel: always on screen, so this is the only part that has to be
        // updated while the menu is closed. Changing the label only when its
        // text actually moves avoids pointless St relayouts.
        setText(this._panelLabel, shortClock(remaining));
        setClass(this._panelLabel, 'dsc-panel-peak', peak);
        setClass(this._panelLabel, 'dsc-panel-off', !peak);
        const kind = peak ? 'peak' : 'off';
        const variant = this._light ? 'light' : 'dark';
        if (this._panelKind !== kind || this._panelVariant !== variant) {
            this._panelKind = kind;
            this._panelVariant = variant;
            this._panelIcon.gicon = this._panelIcons[`${kind}:${variant}`];
        }

        // Everything past here is inside the popup. Doing it while the popup is
        // closed meant relayouting hidden labels and repainting a hidden
        // timeline every second for the whole uptime of the shell.
        if (!this._menuOpen) {
            this._scheduleNext(nowMs, win.end.getTime());
            return;
        }

        // Hero: only the countdown changes each second. The badge and the
        // "Off-peak starts …" line are static for the window/minute and are
        // refreshed in the minute-keyed block below with the GLib.DateTime work.
        setClass(this._dot, 'dsc-dot-peak', peak);
        setClass(this._dot, 'dsc-dot-off', !peak);
        setText(this._badgeLabel, peak ? 'Peak pricing' : 'Off-peak · half price');
        setText(this._countLabel, `${clock(remaining / 1000)} left`);

        // Timeline.
        this._area.queue_repaint();

        // Until label, windows and rates are static for a whole minute (and
        // change on a flip, zone or format change); recompute their date
        // formatting only when the minute, zone, format or UTC offset actually
        // moves. The live countdown still ticks every second.
        const windowsKey = `${Math.floor(nowMs / 60000)}:${this._zone}:${this._twelve}:${this._offsetMinutes}`;
        if (this._windowsKey !== windowsKey) {
            this._windowsKey = windowsKey;
            setText(this._untilLabel, `${peak ? 'Off-peak' : 'Peak'} starts ${flipLabel(win.end, now, this._utc, this._twelve)}`);
            setText(this._windowsCaption, `Price windows · ${this._utc ? 'UTC' : 'your time'}`);
            const items = windowList(now, this._windowRows.length);
            items.forEach((item, i) => {
                const row = this._windowRows[i];
                setClass(row.row, 'dsc-win-peak', item.kind === 'peak');
                setClass(row.row, 'dsc-win-off', item.kind !== 'peak');
                setClass(row.row, 'dsc-win-current', item.current);
                setText(row.kind, item.kind === 'peak' ? 'Peak' : 'Off-peak');
                setText(row.range, sameDay(item.start, item.end, this._utc)
                    ? `${timeLabel(item.start, this._utc, this._twelve)} – ${timeLabel(item.end, this._utc, this._twelve)}`
                    : `${dayTimeLabel(item.start, this._utc, this._twelve)} – ${dayTimeLabel(item.end, this._utc, this._twelve)}`);
                setText(row.meta, item.current
                    ? `${awayLabel(item.end.getTime() - nowMs)} left`
                    : durationLabel(item.end.getTime() - item.start.getTime()));
            });

            setText(this._ratesLabel, `Paying now · ${peak ? 'peak' : 'off-peak'}`);
            const current = peak ? 'peak' : 'off';
            const next = peak ? 'off' : 'peak';
            for (const {model, amounts} of this._rateAmounts) {
                amounts.forEach((label, i) => setText(label, model[current][i]));
            }
            const nextOf = MODELS.map(m => `${m.name} ${m[next].join(' / ')}`).join(' · ');
            setText(this._nextRatesLabel,
                `From ${flipLabel(win.end, now, this._utc, this._twelve)} · ${next === 'peak' ? 'peak' : 'off-peak'}: ${nextOf}`);
        }

        this._scheduleNext(nowMs, win.end.getTime());
    }

    _scheduleNext(nowMs, endMs) {
        if (this._timeoutId) {
            GLib.source_remove(this._timeoutId);
            this._timeoutId = null;
        }
        const delay = refreshDelayMs(nowMs, endMs, this._menuOpen);
        this._timeoutId = GLib.timeout_add(GLib.PRIORITY_DEFAULT, delay, () => {
            this._timeoutId = null;
            this._tick();
            return GLib.SOURCE_REMOVE;
        });
    }

    _updateNotifications(now, win) {
        if (win.kind === this._lastKind)
            return;

        const previous = this._lastKind;
        this._lastKind = win.kind;
        this._settings.set_string('last-kind', win.kind);

        // First run after install only records the kind.
        if (!previous || !this._settings.get_boolean('notify'))
            return;
        if (now.getTime() - currentWindowStart(now).getTime() > NOTIFY_GRACE_MS)
            return;

        const peak = win.kind === 'peak';
        const time = flipLabel(win.end, now, this._utc, this._twelve);
        Main.notify(
            peak ? 'DeepSeek: peak pricing started' : 'DeepSeek: off-peak started (half price)',
            peak ? `Off-peak again ${time}` : `Half price until ${time}`
        );
    }

    _drawTimeline() {
        const cr = this._area.get_context();
        const [width, height] = this._area.get_surface_size();
        if (width <= 0 || height <= 0) {
            cr.$dispose();
            return;
        }

        const now = new Date();
        const segments = displaySegments(now, this._offsetMinutes);
        for (const seg of segments) {
            const x = (seg.start / 1440) * width;
            const w = Math.max(1, ((seg.end - seg.start) / 1440) * width);
            if (seg.kind === 'peak') {
                if (this._light)
                    cr.setSourceRGBA(0.77, 0.11, 0.16, 0.95);
                else
                    cr.setSourceRGBA(0.94, 0.36, 0.33, 0.95);
            } else if (this._light) {
                cr.setSourceRGBA(0.07, 0.50, 0.24, 0.95);
            } else {
                cr.setSourceRGBA(0.34, 0.85, 0.55, 0.95);
            }
            cr.rectangle(x, 1, w, Math.max(1, height - 2));
            cr.fill();
        }

        const minute = (now.getUTCHours() * 60 + now.getUTCMinutes() +
            now.getUTCSeconds() / 60 + this._offsetMinutes + 1440) % 1440;
        if (this._light)
            cr.setSourceRGBA(0.1, 0.1, 0.1, 0.9);
        else
            cr.setSourceRGBA(1, 1, 1, 0.95);
        cr.rectangle((minute / 1440) * width - 1, 0, 2, height);
        cr.fill();
        cr.$dispose();
    }
}
