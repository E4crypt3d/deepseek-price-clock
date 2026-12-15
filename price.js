/* DeepSeek peak/off-peak price logic, ported from deepakness's browser
 * extension https://github.com/deepakness/deepseek-price-clock (price.js, MIT
 * (c) 2026 deepakness). All of the rules below are his work, not mine.
 * Keep SWITCH_MINUTES, WEEKEND_RULE_START and CN_HOLIDAYS in sync with
 * upstream deepakness.com/deepseek.
 */

// Peak window switch instants in UTC minutes-of-day: 01:00 and 06:00 open
// a peak window, 04:00 and 10:00 close one. Everything else is off-peak.
export const SWITCH_MINUTES = [60, 240, 360, 600];

// Since 00:00 Beijing time on Sunday August 23, 2026 (16:00 UTC Saturday
// August 22) the split only applies Monday to Friday Beijing time.
const WEEKEND_RULE_START = Date.UTC(2026, 7, 22, 16);

// Chinese public holidays from the State Council's yearly arrangement, as
// Beijing dates. DeepSeek bills them off-peak all day. Add the next year's
// dates once announced (usually November).
const CN_HOLIDAYS = [
    ['2026-09-25', '2026-09-27'], // Mid-Autumn
    ['2026-10-01', '2026-10-07'], // National Day
    // 2027, State Council notice 国办发明电〔2026〕10号 (published 2026-11-05)
    ['2027-01-01', '2027-01-03'], // New Year
    ['2027-02-05', '2027-02-13'], // Spring Festival
    ['2027-04-03', '2027-04-05'], // Qingming
    ['2027-05-01', '2027-05-05'], // Labour Day
    ['2027-06-09', '2027-06-09'], // Dragon Boat
    ['2027-09-15', '2027-09-15'], // Mid-Autumn
    ['2027-10-01', '2027-10-07'], // National Day
];

const DAY_MS = 86400000;

// Beijing day number for an instant: whole days since the Unix epoch. The old
// form built a Date and a 10-character ISO string for every check, which is
// four allocations per tick to answer a question one integer can answer.
function beijingDay(ms) {
    return Math.floor((ms + 8 * 3600000) / DAY_MS);
}

// The same holiday ranges as CN_HOLIDAYS, as day numbers, worked out once at
// load from the readable dates above. Integer compares keep this cheap; the
// hour of the day never matters to a whole-day rule.
const CN_HOLIDAY_DAYS = CN_HOLIDAYS.map(([from, to]) => [
    Math.floor(Date.parse(`${from}T00:00:00Z`) / DAY_MS),
    Math.floor(Date.parse(`${to}T00:00:00Z`) / DAY_MS),
]);

function isBeijingWeekendMs(ms) {
    // Day 0 of the epoch was a Thursday, so shift by 4 to make Sunday 0.
    const weekday = (((beijingDay(ms) + 4) % 7) + 7) % 7;
    return weekday === 0 || weekday === 6;
}

function isBeijingHolidayMs(ms) {
    const day = beijingDay(ms);
    for (const [from, to] of CN_HOLIDAY_DAYS) {
        if (day >= from && day <= to)
            return true;
    }
    return false;
}

// A Saturday, Sunday or public holiday under the new rules is
// off-peak all day.
function offPeakAllDayMs(ms) {
    return ms >= WEEKEND_RULE_START &&
        (isBeijingWeekendMs(ms) || isBeijingHolidayMs(ms));
}

// Minutes into the UTC day. Whole minutes, as before: seconds never decided a
// price window. The extra `+ 1440) % 1440` keeps pre-1970 instants positive,
// which the Date getters this replaced handled for free.
function minuteOfDayMs(ms) {
    return ((Math.floor(ms / 60000) % 1440) + 1440) % 1440;
}

// Which half of the pricing an instant falls in.
function kindAtMs(ms) {
    if (offPeakAllDayMs(ms))
        return 'off';
    const minuteOfDay = minuteOfDayMs(ms);
    return (minuteOfDay >= 60 && minuteOfDay < 240) ||
        (minuteOfDay >= 360 && minuteOfDay < 600)
        ? 'peak'
        : 'off';
}

export function kindAtInstant(date) {
    return kindAtMs(date.getTime());
}

// A switch minute is a real price change only outside gated weekends/holidays.
function isSwitchMs(ms) {
    const minuteOfDay = minuteOfDayMs(ms);
    for (const m of SWITCH_MINUTES) {
        if (minuteOfDay === m)
            return !offPeakAllDayMs(ms);
    }
    return false;
}

// The next N price changes as absolute instants.
export function nextSwitches(now, count) {
    const t = now.getTime();
    const dayStart = Date.UTC(
        now.getUTCFullYear(),
        now.getUTCMonth(),
        now.getUTCDate()
    );
    const out = [];
    let day = 0;
    let index = 0;
    while (out.length < count) {
        const instant = dayStart + day * DAY_MS + SWITCH_MINUTES[index] * 60000;
        if (instant > t && isSwitchMs(instant))
            out.push({date: new Date(instant), kind: kindAtMs(instant)});
        index++;
        if (index >= SWITCH_MINUTES.length) {
            index = 0;
            day++;
        }
    }
    return out;
}

export function nextSwitch(now) {
    const t = now.getTime();
    const dayStart = Date.UTC(
        now.getUTCFullYear(),
        now.getUTCMonth(),
        now.getUTCDate()
    );
    let day = 0;
    let index = 0;
    for (;;) {
        const instant = dayStart + day * DAY_MS + SWITCH_MINUTES[index] * 60000;
        if (instant > t && isSwitchMs(instant))
            return {date: new Date(instant), kind: kindAtMs(instant)};
        index++;
        if (index >= SWITCH_MINUTES.length) {
            index = 0;
            day++;
        }
    }
}

// Current window plus the instant it ends.
export function currentWindow(now) {
    const t = now.getTime();
    const next = nextSwitch(now);
    return {
        kind: kindAtMs(t),
        nextKind: next.kind,
        end: next.date,
        minuteOfDay: minuteOfDayMs(t),
    };
}

// The instant the window you're in began. Walks back up to 21 days to cross
// any weekend + holiday off-peak stretch.
export function currentWindowStart(now) {
    const t = now.getTime();
    const dayStart = Date.UTC(
        now.getUTCFullYear(),
        now.getUTCMonth(),
        now.getUTCDate()
    );
    let best = null;
    for (let day = -21; day <= 0; day++) {
        for (let i = 0; i < SWITCH_MINUTES.length; i++) {
            const instant = dayStart + day * DAY_MS + SWITCH_MINUTES[i] * 60000;
            if (instant <= t &&
                isSwitchMs(instant) &&
                (best === null || instant > best))
                best = instant;
        }
    }
    return new Date(best ?? t - DAY_MS);
}

// A list of windows as start/end pairs, opening with the active window.
export function windowList(now, count) {
    const upcoming = nextSwitches(now, count);
    let start = currentWindowStart(now);
    let kind = kindAtInstant(now);
    const out = [];
    for (let i = 0; i < count; i++) {
        out.push({
            start,
            end: upcoming[i].date,
            kind,
            current: i === 0,
        });
        start = upcoming[i].date;
        kind = upcoming[i].kind;
    }
    return out;
}

// Rebuild the 24-hour day bar in display time (offsetMinutes ahead of UTC).
export function displaySegments(now, offsetMinutes) {
    // Midnight of the day being displayed, worked out from the requested
    // offset rather than the host time zone, so the bar is correct for any
    // offset the caller passes. Plain integer arithmetic rather than a Date
    // round trip: this runs on every repaint of the bar.
    const shifted = now.getTime() + offsetMinutes * 60000;
    const dayStart = Math.floor(shifted / DAY_MS) * DAY_MS - offsetMinutes * 60000;
    const boundaries = [0, 1440];
    for (const m of SWITCH_MINUTES)
        boundaries.push(((m + offsetMinutes) % 1440 + 1440) % 1440);
    boundaries.push(((960 + offsetMinutes) % 1440 + 1440) % 1440);
    boundaries.sort((a, b) => a - b);

    // Merge as the slices are sampled, so no intermediate list is built.
    const merged = [];
    for (let i = 0; i < boundaries.length - 1; i++) {
        const start = boundaries[i];
        const end = boundaries[i + 1];
        if (end <= start)
            continue;
        // Sample the middle of the slice so a boundary minute never decides
        // the colour of the slice on its own.
        const kind = kindAtMs(dayStart + (start + 0.5) * 60000);
        const last = merged[merged.length - 1];
        if (last && last.kind === kind)
            last.end = end;
        else
            merged.push({start, end, kind});
    }
    return merged;
}

// How long the indicator may sleep before its next tick. While the popup is
// open the live countdown needs a tick per second; while it is closed and the
// panel shows h:mm, a tick once a minute is enough. The next price flip is
// still scheduled explicitly (plus a few ms of slack), so wakeups drop from
// 1 Hz to ~1/min without making a flip wait for the timer.
//
// `nowMs` and `endMs` are Unix milliseconds; `endMs` is this window's end from
// `currentWindow(now)` (a real switch instant).
export const REFRESH_CAP_MS = 60000;
export function refreshDelayMs(nowMs, endMs, menuOpen) {
    const remaining = Math.max(0, endMs - nowMs);
    // A displayed second changes when `floor(remaining / 1000)` drops.
    const toNextSecond = (remaining % 1000) + 1;

    let delay;
    if (menuOpen || remaining < 3600000) {
        // Open menu: h:mm:ss; closed panel in the last hour: m:ss.
        delay = toNextSecond;
    } else {
        // Closed panel above one hour shows h:mm. Translating that label's next
        // change into remaining-ms gives the next whole minute block; +1 lands
        // just after the second where floor(sec/60) decreases.
        const sec = Math.floor(remaining / 1000);
        const nextMinuteBlock = Math.floor(sec / 60) * 60;
        delay = remaining - nextMinuteBlock * 1000 + 1;
    }

    // Fire just after the flip so the new state is what `_tick` sees.
    const toFlip = remaining + 50;
    return Math.min(REFRESH_CAP_MS, Math.max(1, Math.min(delay, toFlip)));
}

// Rates per 1M tokens, from the popup's static table.
export const MODELS = [
    {name: 'V4.1 Flash', off: ['$0.15', '$0.003', '$0.60'], peak: ['$0.30', '$0.006', '$1.20']},
    {name: 'V4 Pro', off: ['$0.66', '$0.022', '$1.98'], peak: ['$1.32', '$0.044', '$3.96']},
];
