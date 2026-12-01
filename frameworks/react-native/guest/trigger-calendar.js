// Calendar arithmetic uses UTC as a civil date axis. Convert to an instant only
// after matching the requested components in the trigger's own time zone.
const process = require('node:process');
const DAY = 86400000;
const ranges = {
  month: [1, 12],
  day: [1, 31],
  hour: [0, 23],
  minute: [0, 59],
  second: [0, 59],
  weekday: [1, 7],
  weekOfYear: [1, 53],
  weekOfMonth: [0, 6],
  weekdayOrdinal: [1, 5],
};
function civil(year, month, day) {
  const date = new Date(0);
  date.setUTCFullYear(year, month - 1, day);
  return date.getTime();
}
function formatter(zone) {
  return new Intl.DateTimeFormat('en-US', {
    timeZone: zone,
    year: 'numeric',
    month: 'numeric',
    day: 'numeric',
    hour: 'numeric',
    minute: 'numeric',
    second: 'numeric',
    hourCycle: 'h23',
  });
}
function localTime(format, instant) {
  const p = Object.fromEntries(format.formatToParts(instant).map(({ type, value }) => [type, Number(value)]));
  return civil(p.year, p.month, p.day) + ((p.hour * 60 + p.minute) * 60 + p.second) * 1000;
}
function weekOne(year, month) {
  const fourth = civil(year, month, 4);
  return fourth - ((new Date(fourth).getUTCDay() + 6) % 7) * DAY;
}
function matches(day, c) {
  const d = new Date(day),
    y = d.getUTCFullYear(),
    m = d.getUTCMonth() + 1,
    n = d.getUTCDate(),
    weekday = d.getUTCDay() + 1;
  if ((c.month && m !== c.month) || (c.day && n !== c.day)) return false;
  if ((c.year != null && c.year !== y) || (c.weekday && weekday !== c.weekday)) return false;
  if (c.weekdayOrdinal && Math.ceil(n / 7) !== c.weekdayOrdinal) return false;
  if (c.weekOfMonth != null && Math.floor((day - weekOne(y, m)) / (7 * DAY)) + 1 !== c.weekOfMonth) return false;
  if (c.weekOfYear) {
    const start =
      day >= weekOne(y + 1, 1) ? weekOne(y + 1, 1) : day < weekOne(y, 1) ? weekOne(y - 1, 1) : weekOne(y, 1);
    if (Math.floor((day - start) / (7 * DAY)) + 1 !== c.weekOfYear) return false;
  }
  return true;
}
function calendarDate(c, now, format) {
  if (
    !Object.keys(c).length ||
    Object.entries(c).some(
      ([k, v]) => !Number.isInteger(v) || (ranges[k] && (v < ranges[k][0] || v > ranges[k][1])),
    )
  )
    return null;
  const current = localTime(format, now),
    today = Math.floor(current / DAY) * DAY;
  // Foundation's next-time-preserving-smaller-components policy starts at
  // the next month when an absolute date overflows. Missing time fields
  // inherit the local wall clock in this case (observed on both runtimes).
  if (c.year != null && c.month && c.day > new Date(civil(c.year, c.month + 1, 0)).getUTCDate()) {
    const nextMonth = new Date(civil(c.year, c.month + 1, 1));
    const clock = new Date(current);
    c = {
      hour: clock.getUTCHours(),
      minute: clock.getUTCMinutes(),
      second: clock.getUTCSeconds(),
      ...c,
      year: nextMonth.getUTCFullYear(),
      month: nextMonth.getUTCMonth() + 1,
      day: 1,
    };
  } else if (Object.keys(c).every((k) => k === 'year' || k === 'month')) {
    c = { month: 1, day: 1, ...c };
  }
  const year = new Date(today).getUTCFullYear();
  // Gregorian weekdays and leap years repeat every 400 years.
  const end = civil(c.year == null ? year + 401 : c.year + 1, 1, 1);
  const hasDay = Object.keys(c).some((k) => !['hour', 'minute', 'second'].includes(k));
  const hours =
    c.hour != null
      ? [c.hour]
      : hasDay && c.minute == null && c.second == null
        ? [0]
        : Array.from({ length: 24 }, (_, i) => i);
  const minutes = c.minute != null ? [c.minute] : c.second == null ? [0] : Array.from({ length: 60 }, (_, i) => i);
  for (let day = Math.max(today, c.year == null ? today : civil(c.year, 1, 1)); day < end; day += DAY) {
    if (!matches(day, c)) continue;
    const offsets = [day - DAY, day + DAY].map((t) => localTime(format, t) - t);
    for (const hour of hours)
      for (const minute of minutes) {
        const wall = day + ((hour * 60 + minute) * 60 + (c.second ?? 0)) * 1000;
        const candidates = [...new Set(offsets.map((o) => wall - o))].sort((a, b) => a - b);
        const exact = candidates.filter((t) => localTime(format, t) === wall);
        const t = exact[0] ?? candidates[candidates.length - 1];
        if (t > now) return t;
      }
  }
  return null;
}
function compileTrigger(t, now = Date.now(), zone = process.env.TZ || 'America/Los_Angeles') {
  if (t == null) return { trigger: null, due: now };
  if (['timeInterval', 'date'].includes(t.type)) {
    const seconds = t.type === 'date' ? (Math.trunc(t.timestamp / 1000) * 1000 - now) / 1000 : t.seconds;
    const repeats = t.type === 'timeInterval' && !!t.repeats;
    if (!Number.isFinite(seconds) || seconds <= 0 || (repeats && seconds < 60))
      throw Error('Invalid trigger specification');
    return {
      due: Math.min(Number.MAX_VALUE, now + seconds * 1000),
      trigger: {
        type: 'timeInterval',
        class: 'UNTimeIntervalNotificationTrigger',
        seconds,
        repeats,
        dateComponents: null,
      },
    };
  }
  const calendar = t.type === 'calendar';
  if (!calendar && !['daily', 'weekly', 'monthly', 'yearly'].includes(t.type))
    throw Error('Invalid trigger specification');
  const components = {};
  for (const key of ['year', ...Object.keys(ranges)]) if (t[key] != null) components[key] = t[key];
  if (t.type === 'yearly') components.month++;
  let timeZone = t.timezone ?? null,
    format;
  try {
    format = formatter(timeZone ?? zone);
  } catch {
    timeZone = null;
    format = formatter(zone);
  }
  const dateComponents = {
    ...(calendar ? {} : { calendar: null }),
    timeZone: timeZone === 'UTC' ? 'GMT' : timeZone,
    isLeapMonth: false,
    isRepeatedDay: false,
    ...components,
  };
  return {
    due: calendarDate(components, now, format),
    trigger: {
      class: 'UNCalendarNotificationTrigger',
      type: 'calendar',
      repeats: calendar ? !!t.repeats : true,
      dateComponents,
    },
  };
}
exports.compileTrigger = compileTrigger;
