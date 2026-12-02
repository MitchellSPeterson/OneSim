// EventKit model for expo-calendar 58.0.8. Expand recurrence on a civil-date
// axis so weekly and daily appointments retain their wall time across DST.
const DAY = 86400000;
const clone = (value) => JSON.parse(JSON.stringify(value));
const iso = (instant) => new Date(instant).toISOString();
const systemZone = () => Intl.DateTimeFormat().resolvedOptions().timeZone;
function zoneClock(timeZone) {
  if (timeZone === 'UTC' || timeZone === 'GMT') return { wall: (t) => t, instant: (t) => t };
  const formatter = new Intl.DateTimeFormat('en-US', {
    timeZone,
    year: 'numeric',
    month: 'numeric',
    day: 'numeric',
    hour: 'numeric',
    minute: 'numeric',
    second: 'numeric',
    hourCycle: 'h23',
  });
  function wall(t) {
    const p = Object.fromEntries(formatter.formatToParts(t).map(({ type, value }) => [type, Number(value)]));
    const date = new Date(t);
    date.setUTCFullYear(p.year, p.month - 1, p.day);
    date.setUTCHours(p.hour, p.minute, p.second);
    return +date;
  }
  function instant(t) {
    const before = t - DAY,
      after = t + DAY;
    const first = t - (wall(before) - before);
    if (wall(first) === t) return first;
    const second = t - (wall(after) - after);
    return wall(second) === t ? second : Math.max(first, second);
  }
  return { wall, instant };
}
function dayOf(year, month, day) {
  const d = new Date(0);
  return d.setUTCFullYear(year, month, day);
}
function periodStart(t, frequency) {
  const d = new Date(t);
  switch (frequency) {
    case 'weekly':
      return t - ((d.getUTCDay() + 6) % 7) * DAY;
    case 'monthly':
      return dayOf(d.getUTCFullYear(), d.getUTCMonth(), 1);
    case 'yearly':
      return dayOf(d.getUTCFullYear(), 0, 1);
    default:
      return t;
  }
}
function advance(t, frequency, count) {
  const d = new Date(t);
  switch (frequency) {
    case 'weekly':
      return t + 7 * count * DAY;
    case 'monthly':
      return d.setUTCMonth(d.getUTCMonth() + count);
    case 'yearly':
      return d.setUTCFullYear(d.getUTCFullYear() + count);
    default:
      return t + count * DAY;
  }
}
function includesIndex(list, index, length) {
  return !list?.length || list.includes(index) || list.includes(index - length - 1);
}
function matchesRule(t, anchor, r) {
  const d = new Date(t),
    year = d.getUTCFullYear(),
    month = d.getUTCMonth(),
    day = d.getUTCDate();
  const yearStart = dayOf(year, 0, 1),
    yearEnd = dayOf(year + 1, 0, 1);
  const yearDay = 1 + (t - yearStart) / DAY,
    yearDays = (yearEnd - yearStart) / DAY;
  const monthDays = new Date(dayOf(year, month + 1, 0)).getUTCDate();
  if (r.monthsOfTheYear?.length && !r.monthsOfTheYear.includes(month + 1)) return false;
  if (!includesIndex(r.daysOfTheMonth, day, monthDays) || !includesIndex(r.daysOfTheYear, yearDay, yearDays))
    return false;
  if (r.weeksOfTheYear?.length) {
    const start = periodStart(yearStart + 3 * DAY, 'weekly');
    const next = periodStart(yearEnd + 3 * DAY, 'weekly');
    if (!includesIndex(r.weeksOfTheYear, 1 + Math.floor((t - start) / (7 * DAY)), (next - start) / (7 * DAY)))
      return false;
  }
  if (r.daysOfTheWeek?.length) {
    const annual = r.frequency === 'yearly' && !r.monthsOfTheYear?.length;
    const n = annual ? yearDay : day,
      total = annual ? yearDays : monthDays;
    return r.daysOfTheWeek.some(
      ({ dayOfTheWeek, weekNumber }) =>
        dayOfTheWeek === d.getUTCDay() + 1 &&
        (!weekNumber || weekNumber === Math.ceil(n / 7) || weekNumber === -Math.ceil((total - n + 1) / 7)),
    );
  }
  if (r.daysOfTheMonth?.length || r.daysOfTheYear?.length || r.weeksOfTheYear?.length) return true;
  if (r.frequency === 'weekly') return d.getUTCDay() === anchor.getUTCDay();
  if (r.frequency === 'yearly' && !r.monthsOfTheYear?.length && month !== anchor.getUTCMonth()) return false;
  return r.frequency === 'daily' || day === anchor.getUTCDate();
}
function periodDistance(from, to, frequency) {
  if (frequency === 'daily' || frequency === 'weekly') return (to - from) / (frequency === 'weekly' ? 7 * DAY : DAY);
  const a = new Date(from),
    b = new Date(to),
    years = b.getUTCFullYear() - a.getUTCFullYear();
  return frequency === 'yearly' ? years : years * 12 + b.getUTCMonth() - a.getUTCMonth();
}
function* occurrences(event, end, from = -Infinity) {
  const first = Date.parse(event.startDate);
  if (first >= end) return;
  if (first >= from) yield first;
  const rule = event.recurrenceRule;
  if (!rule || rule.occurrence === 1) return;
  const zone = zoneClock(event.timeZone || systemZone());
  const wall = zone.wall(first),
    day = Math.floor(wall / DAY) * DAY,
    clock = wall - day;
  const anchor = new Date(day),
    stop = Math.min(end, rule.endDate ? Date.parse(rule.endDate) + 1 : Infinity);
  let count = 1,
    begin = periodStart(day, rule.frequency);
  if (!rule.occurrence && from > first) {
    const queryDay = Math.floor(zone.wall(from) / DAY) * DAY;
    const distance = periodDistance(begin, periodStart(queryDay, rule.frequency), rule.frequency);
    begin = advance(begin, rule.frequency, Math.floor(distance / rule.interval) * rule.interval);
  }
  // A rule with mutually exclusive filters can never match after a complete
  // Gregorian cycle at the same interval phase.
  let emptyCycleStart;
  for (let p = begin; p < stop + DAY; p = advance(p, rule.frequency, rule.interval)) {
    const cycleDay = ((p % (146097 * DAY)) + 146097 * DAY) % (146097 * DAY);
    if (emptyCycleStart === cycleDay) return;
    if (p > day) emptyCycleStart ??= cycleDay;
    const limit = advance(p, rule.frequency, 1),
      candidates = [];
    for (let d = p; d < limit; d += DAY) if (matchesRule(d, anchor, rule)) candidates.push(d);
    for (let i = 0; i < candidates.length; i++) {
      if (candidates[i] <= day || !includesIndex(rule.setPositions, i + 1, candidates.length)) continue;
      const start = zone.instant(candidates[i] + clock);
      if (start >= stop) return;
      emptyCycleStart = undefined;
      if (start >= from) yield start;
      if (++count === rule.occurrence) return;
    }
  }
}
module.exports = function calendarModule(rt, h, ctx) {
  const { SharedObject } = h.expo;
  const source = { id: 'local', type: 'local', name: 'On My iPhone' };
  function calendar(id, title, entityType) {
    return {
      id,
      title,
      entityType,
      source,
      type: 'local',
      color: '#3478F6',
      allowsModifications: true,
      allowedAvailabilities: [],
    };
  }
  const virtual = calendar('virtual', 'Calendar', 'event');
  const seed = {
    sequence: 0,
    calendars: [calendar('events', 'Calendar', 'event'), calendar('reminders', 'Reminders', 'reminder')],
    events: [],
    reminders: [],
  };
  const store = ctx.store('calendar.json', seed);
  function fail(name, message) {
    throw ctx.coded(name, message);
  }
  const plistKeys = {
    calendar: 'NSCalendarsFullAccessUsageDescription',
    calendarWriteOnly: 'NSCalendarsWriteOnlyAccessUsageDescription',
    reminders: 'NSRemindersFullAccessUsageDescription',
  };
  function permission(key, next = false) {
    let result = ctx.permission(key);
    if (!ctx.usage(key) || (key === 'calendar' && !result.granted && ctx.permission('calendarWriteOnly').granted))
      result = { ...result, status: 'denied', granted: false, canAskAgain: false };
    if (next && key !== 'reminders' && !ctx.usage(key))
      fail(
        'MissingCalendarPListValueException',
        'This app is missing ' +
          plistKeys[key] +
          ", so calendar methods will fail. Add this key to your bundle's Info.plist",
      );
    return next ? { ...result, canAskAgain: result.status === 'undetermined' } : result;
  }
  async function request(key, next = false) {
    permission(key, next);
    if (ctx.usage(key)) await ctx.requestPermission(key);
    return permission(key, next);
  }
  function granted(key) {
    return permission(key).granted;
  }
  function requireAccess(key) {
    if (!granted(key) && !(key === 'calendarWriteOnly' && granted('calendar')))
      fail('MissingPermissionsException', key.toUpperCase() + ' permission is required to do this operation');
  }
  function date(value) {
    const t =
      typeof value === 'number'
        ? value
        : typeof value === 'string' && /^[-+\d]+-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d+)?(?:Z|[+-]\d\d:?\d\d)$/.test(value)
          ? Date.parse(value)
          : NaN;
    if (!Number.isFinite(+new Date(t)))
      fail(
        'InvalidDateFormatException',
        "JSON String could not be interpreted as a date. Expected format: YYYY-MM-DD'T'HH:mm:ss.sssZ",
      );
    return t;
  }
  function find(rows, id, kind) {
    const row = rows.find((r) => r.id === id);
    if (!row)
      fail(
        kind === 'Calendar' ? 'CalendarIdNotFoundException' : kind + 'NotFoundException',
        kind + ' with id ' + id + ' could not be found',
      );
    return row;
  }
  function defaultCal(db, type) {
    return (
      db.calendars.find((c) => c.entityType === type) ||
      fail('DefaultCalendarNotFoundException', 'Could not find the default calendar')
    );
  }
  function listCalendars(type, next) {
    const db = store.read();
    let rows = [];
    if (type != null && !['event', 'reminder'].includes(type))
      fail('InvalidCalendarEntityException', 'Calendar entityType ' + type + ' is not supported');
    if (type == null || type === 'event') {
      requireAccess(next ? 'calendarWriteOnly' : 'calendar');
      rows = granted('calendar') ? db.calendars.filter((c) => c.entityType === 'event') : [virtual];
    }
    if (type == null || type === 'reminder') {
      requireAccess('reminders');
      rows = rows.concat(db.calendars.filter((c) => c.entityType === 'reminder'));
    }
    return rows;
  }
  function saveCalendar(input) {
    const db = store.read();
    const old = input.id && find(db.calendars, input.id, 'Calendar');
    const type = old?.entityType ?? input.entityType;
    if (!['event', 'reminder'].includes(type))
      fail('EntityNotSupportedException', 'Calendar entityType is not supported');
    requireAccess(type === 'event' ? 'calendar' : 'reminders');
    if (!old && input.title == null) fail('MissingParameterException', 'Missing parameter: title');
    if (input.sourceId != null && input.sourceId !== source.id)
      fail('SourceNotFoundException', 'Source with id ' + input.sourceId + ' was not found');
    const row = old || calendar('calendar-' + ++db.sequence, input.title, type);
    if (input.title != null) row.title = input.title;
    if (input.color != null)
      row.color =
        typeof input.color === 'number'
          ? '#' + (input.color & 0xffffff).toString(16).padStart(6, '0').toUpperCase()
          : input.color;
    if (!old) db.calendars.push(row);
    store.write(db);
    return row;
  }
  function deleteCalendar(id) {
    requireAccess('calendar');
    const db = store.read();
    find(db.calendars, id, 'Calendar');
    db.calendars = db.calendars.filter((c) => c.id !== id);
    db.events = db.events.filter((e) => e.calendarId !== id);
    db.reminders = db.reminders.filter((r) => r.calendarId !== id);
    store.write(db);
  }
  function properties(old, input, nullable, reminder) {
    const row = { ...old };
    for (const key of ['title', 'location', 'notes', 'url', 'allDay', 'availability', 'completed', 'timeZone']) {
      if (input[key] != null) row[key] = input[key];
    }
    if (input.availability != null && !['free', 'busy', 'unavailable', 'tentative'].includes(input.availability))
      row.availability = 'notSupported';
    if (row.timeZone) {
      try {
        zoneClock(row.timeZone);
      } catch {
        fail('InvalidTimeZoneException', 'Invalid time zone: ' + row.timeZone);
      }
    }
    for (const key of ['startDate', ...(reminder ? ['dueDate', 'completionDate'] : ['endDate'])])
      if (input[key] != null) row[key] = iso(date(input[key]));
    if (input.alarms != null)
      row.alarms = input.alarms
        .filter((a) => a && (a.relativeOffset != null || a.absoluteDate != null || a.structuredLocation))
        .map((a) => {
          const alarm = { relativeOffset: a.absoluteDate != null ? 0 : (a.relativeOffset ?? 0) };
          if (a.absoluteDate != null) alarm.absoluteDate = iso(date(a.absoluteDate));
          const l = a.structuredLocation;
          if (l?.coords)
            alarm.structuredLocation = {
              title: l.title,
              radius: l.radius ?? 0,
              proximity: l.proximity || 'None',
              coord: clone(l.coords),
            };
          return alarm;
        });
    const rule = input.recurrenceRule;
    if (rule && ['daily', 'weekly', 'monthly', 'yearly'].includes(rule.frequency)) {
      row.recurrenceRule = { ...clone(rule), interval: Math.max(1, Math.trunc(rule.interval || 1)) };
      if (rule.endDate != null) {
        row.recurrenceRule.endDate = iso(date(rule.endDate));
        delete row.recurrenceRule.occurrence;
      }
    }
    for (const k of nullable || [])
      if (
        [
          'location',
          'notes',
          'url',
          'alarms',
          'recurrenceRule',
          'timeZone',
          ...(reminder ? ['startDate', 'dueDate', 'completionDate'] : []),
        ].includes(k)
      )
        delete row[k];
    row.lastModifiedDate = iso(Date.now());
    return row;
  }
  function occurrenceEnd(series) {
    const start = date(series.startDate),
      end = date(series.endDate);
    if (!series.allDay) return (t) => t + (end - start);
    const zone = zoneClock(series.timeZone || systemZone());
    const civilDuration = zone.wall(end) - zone.wall(start);
    return (t) => zone.instant(zone.wall(t) + civilDuration);
  }
  function rowAt(series, t, end = occurrenceEnd(series)(t)) {
    return {
      ...series,
      startDate: iso(t),
      endDate: iso(end),
      originalStartDate: iso(t),
    };
  }
  function occurrenceAt(series, when) {
    if (when == null && !series.excluded?.includes(series.startDate)) return series;
    if (when == null) {
      const excluded = new Set(series.excluded);
      for (const t of occurrences(series, 8640000000000000)) {
        if (!excluded.has(iso(t))) return rowAt(series, t);
      }
      return null;
    }
    const t = date(when);
    if (series.excluded?.includes(iso(t))) return null;
    for (const start of occurrences(series, t + 1, t)) {
      if (t === start) return rowAt(series, t);
    }
    return null;
  }
  function eventAt(db, id, when) {
    const row = occurrenceAt(find(db.events, id, 'Event'), when);
    if (!row) fail('EventNotFoundException', 'Event with id ' + id + ' could not be found');
    return row;
  }
  function listEvents(ids, from, to) {
    requireAccess('calendar');
    const start = date(from),
      end = date(to),
      rows = [];
    if (end <= start) return [];
    const calendarIds = new Set(ids);
    for (const e of store.read().events) {
      if (calendarIds.size && !calendarIds.has(e.calendarId)) continue;
      const excluded = new Set(e.excluded);
      const duration = date(e.endDate) - date(e.startDate);
      const endOf = occurrenceEnd(e);
      for (const t of occurrences(e, end, start - duration - (e.allDay ? DAY : 0))) {
        if (excluded.has(iso(t))) continue;
        const finish = endOf(t);
        if (finish < start || (finish === start && t !== finish)) continue;
        rows.push(e.recurrenceRule ? rowAt(e, t, finish) : e);
      }
    }
    return rows.sort((a, b) => date(a.startDate) - date(b.startDate));
  }
  function cutSeries(series, first, future) {
    if (future)
      series.recurrenceRule = { ...series.recurrenceRule, endDate: iso(date(first) - 1), occurrence: undefined };
    else series.excluded = [...(series.excluded || []), first];
  }
  function applyEvent(db, input, options = {}, nullable, access = 'calendar') {
    if (access) requireAccess(access);
    const series = input.id && find(db.events, input.id, 'Event');
    const old = series && (access === null ? series : eventAt(db, input.id, input.instanceStartDate));
    const cid = input.calendarId ?? old?.calendarId;
    if (!cid) fail('CalendarIdRequiredException', 'CalendarId is required');
    if (access === 'calendarWriteOnly' && !granted('calendar') && cid !== virtual.id)
      fail('CalendarIdNotFoundException', 'Calendar with id ' + cid + ' could not be found');
    const cal = cid === virtual.id ? defaultCal(db, 'event') : find(db.calendars, cid, 'Calendar');
    if (cal.entityType !== 'event')
      fail('InvalidCalendarTypeException', 'Calendar with id ' + cid + ' is not of type `event`');
    const row = properties(
      old || {
        title: '',
        allDay: false,
        availability: 'notSupported',
        status: 'none',
        isDetached: false,
        creationDate: iso(Date.now()),
      },
      input,
      nullable,
      false,
    );
    if (!row.startDate || !row.endDate || date(row.endDate) < date(row.startDate))
      fail('InvalidDateFormatException', 'Event requires a valid start and end date');
    if (row.allDay) {
      const zone = zoneClock(row.timeZone || systemZone());
      const firstDay = Math.floor(zone.wall(date(row.startDate)) / DAY) * DAY;
      const lastDay = Math.floor(zone.wall(date(row.endDate)) / DAY) * DAY;
      row.startDate = iso(zone.instant(firstDay));
      row.endDate = iso(zone.instant(Math.max(firstDay + DAY, lastDay)));
    }
    row.calendarId = cal.id;
    if (access !== null && series?.recurrenceRule && (!options?.futureEvents || old.startDate !== series.startDate)) {
      if (options?.futureEvents && row.recurrenceRule?.occurrence && !input.recurrenceRule) {
        let skipped = 0;
        for (const _ of occurrences(series, date(old.startDate))) skipped++;
        row.recurrenceRule = { ...row.recurrenceRule, occurrence: row.recurrenceRule.occurrence - skipped };
      }
      cutSeries(series, old.startDate, options?.futureEvents);
      if (options?.futureEvents && series.excluded?.length) {
        const shift = date(row.startDate) - date(old.startDate);
        row.excluded = series.excluded.filter((d) => date(d) >= date(old.startDate)).map((d) => iso(date(d) + shift));
      } else delete row.excluded;
      if (!options?.futureEvents) {
        delete row.recurrenceRule;
        row.isDetached = true;
        row.originalStartDate = old.startDate;
      }
      row.id = null;
    }
    if (!row.id) {
      row.id = 'event-' + ++db.sequence;
      db.events.push(row);
    } else db.events[db.events.indexOf(series)] = row;
    return row;
  }
  function saveEvent(input, options, nullable, access) {
    const db = store.read();
    const row = applyEvent(db, input, options, nullable, access);
    store.write(db);
    return row;
  }
  function deleteEvent(input, opts = {}) {
    requireAccess('calendar');
    if (!input.id) fail('EventIdRequiredException', 'Event Id is required');
    const db = store.read();
    const series = db.events.find((e) => e.id === input.id);
    if (!series) return;
    const row = occurrenceAt(series, input.instanceStartDate);
    if (!row) return;
    if (series.recurrenceRule && (!opts?.futureEvents || row.startDate !== series.startDate))
      cutSeries(series, row.startDate, opts?.futureEvents);
    else db.events = db.events.filter((e) => e !== series);
    store.write(db);
  }
  function saveReminder(input, nullable) {
    requireAccess('reminders');
    const db = store.read();
    const old = input.id && find(db.reminders, input.id, 'Reminder');
    const cid = old?.calendarId ?? input.calendarId ?? defaultCal(db, 'reminder').id;
    if (find(db.calendars, cid, 'Calendar').entityType !== 'reminder')
      fail('InvalidCalendarTypeException', 'Calendar with id ' + cid + ' is not of type `reminder`');
    const row = properties(
      old || {
        id: 'reminder-' + ++db.sequence,
        calendarId: cid,
        title: '',
        completed: false,
        allDay: false,
        creationDate: iso(Date.now()),
      },
      input,
      nullable,
      true,
    );
    if (row.recurrenceRule && !row.dueDate)
      fail('DueDateRequiredException', 'A repeating reminder must have a due date.');
    if (input.completed === true && !row.completionDate) row.completionDate = iso(Date.now());
    if (input.completed === false) delete row.completionDate;
    if (input.completionDate != null && input.completed == null) row.completed = true;
    if (input.allDay) {
      const z = zoneClock(systemZone());
      for (const field of ['startDate', 'dueDate'])
        if (row[field]) row[field] = iso(z.instant(Math.floor(z.wall(date(row[field])) / DAY) * DAY));
    }
    if (row.completed && !old?.completed && row.recurrenceRule) {
      const occurrencesByDueDate = occurrences({ ...row, startDate: row.dueDate }, 8640000000000000);
      occurrencesByDueDate.next();
      const following = occurrencesByDueDate.next();
      if (!following.done) {
        const subsequent = { ...row, id: 'reminder-' + ++db.sequence, completed: false, dueDate: iso(following.value) };
        delete subsequent.completionDate;
        if (row.startDate) subsequent.startDate = iso(following.value + date(row.startDate) - date(row.dueDate));
        if (row.recurrenceRule.occurrence)
          subsequent.recurrenceRule = { ...row.recurrenceRule, occurrence: row.recurrenceRule.occurrence - 1 };
        db.reminders.push(subsequent);
      }
      delete row.recurrenceRule;
    }
    if (old) db.reminders[db.reminders.indexOf(old)] = row;
    else db.reminders.push(row);
    store.write(db);
    return row;
  }
  function deleteReminder(id) {
    requireAccess('reminders');
    const db = store.read();
    find(db.reminders, id, 'Reminder');
    db.reminders = db.reminders.filter((r) => r.id !== id);
    store.write(db);
  }
  function reminders(ids, from, to, status) {
    requireAccess('reminders');
    if (status != null && !['completed', 'incomplete'].includes(status))
      fail('InvalidStatusExceptions', '`' + status + '` is not a valid reminder status');
    const filteredIds = new Set(ids?.filter(Boolean));
    const start = from == null ? null : date(from),
      end = to == null ? null : date(to);
    return store.read().reminders.filter((r) => {
      if (filteredIds.size && !filteredIds.has(r.calendarId)) return false;
      if (!status) return true;
      if (r.completed !== (status === 'completed')) return false;
      const field = r.completed ? r.completionDate : r.dueDate;
      return (start == null || (field && date(field) >= start)) && (end == null || (field && date(field) <= end));
    });
  }
  function serialize(row, reminder = false) {
    const result = clone(row);
    delete result.excluded;
    delete result.attendees;
    if (reminder) delete result.allDay;
    if (result.recurrenceRule) delete result.recurrenceRule.weeksOfTheYear;
    if (row.timeZone) {
      result.timeZone = new Intl.DateTimeFormat('en-US', { timeZone: row.timeZone, timeZoneName: 'short' })
        .formatToParts(Date.UTC(2026, 0, 1))
        .find((p) => p.type === 'timeZoneName').value;
    }
    return result;
  }
  let presenting = false;
  async function dialog(kind, input = {}) {
    if (presenting)
      fail(
        'EventDialogInProgressException',
        'Different calendar dialog is already being presented. Await its result before presenting another.',
      );
    presenting = true;
    try {
      const db = store.read(),
        existing = kind !== 'create';
      if (existing) requireAccess('calendar');
      const event = existing ? eventAt(db, input.id, input.instanceStartDate) : input;
      const canRespond = event.attendees?.some((a) => a.isCurrentUser);
      const viewChoices = ['Done'];
      if (input.allowsEditing) viewChoices.push('Edit', 'Delete');
      if (canRespond) viewChoices.push('Accept', 'Maybe', 'Decline');
      let reply;
      if (kind === 'view') {
        reply = await ctx.panel(
          'Event Details',
          [event.title, event.location, event.startDate, event.endDate, event.notes].filter(Boolean).join('\n'),
          viewChoices,
        );
        const response = { Accept: 'accepted', Maybe: 'tentative', Decline: 'declined' }[reply];
        if (response && canRespond) {
          const latest = store.read();
          const attendee = find(latest.events, input.id, 'Event').attendees.find((a) => a.isCurrentUser);
          attendee.status = response;
          store.write(latest);
          return { action: 'responded' };
        }
      }
      const start = event.startDate ?? Date.now();
      const editable = [
        { key: 'title', label: 'Title', value: event.title ?? '' },
        { key: 'location', label: 'Location', value: event.location ?? '' },
        { key: 'startDate', label: 'Starts', value: iso(date(start)) },
        { key: 'endDate', label: 'Ends', value: iso(date(event.endDate ?? date(start) + 3600000)) },
        { key: 'notes', label: 'Notes', value: event.notes ?? '' },
      ];
      if (kind !== 'view' || reply === 'Edit') {
        reply = await ctx.panel(
          existing ? 'Edit Event' : 'New Event',
          '',
          existing ? ['Save', 'Delete', 'Cancel'] : ['Add', 'Cancel'],
          editable,
        );
      }
      if (reply === 'Delete') {
        deleteEvent(input);
        return { action: 'deleted', ...(kind === 'view' ? {} : { id: null }) };
      }
      if (reply === 'Done') return { action: 'done' };
      if (reply === 'Add' || reply === 'Save') {
        const edits = Object.fromEntries(editable.map((field) => [field.key, field.value]));
        const saved = existing
          ? saveEvent({ ...input, ...edits })
          : saveEvent(
              {
                ...input,
                ...edits,
                calendarId: input.calendarId ?? defaultCal(store.read(), 'event').id,
              },
              {},
              null,
              null,
            );
        return kind === 'view' ? { action: 'done' } : { action: 'saved', id: saved.id };
      }
      return { action: 'canceled', ...(kind === 'view' ? {} : { id: null }) };
    } finally {
      presenting = false;
    }
  }
  const records = new WeakMap(),
    spans = new WeakMap();
  function current(instance, calendar = false) {
    return (
      records.get(instance) ||
      fail(
        calendar ? 'CalendarNoLongerExistsException' : 'ItemNoLongerExistsException',
        calendar ? 'The specified calendar no longer exists.' : 'The specified calendar item no longer exists.',
      )
    );
  }
  function wrap(Type, row) {
    const obj = new Type();
    records.set(obj, row);
    return obj;
  }
  function target(instance) {
    const e = current(instance);
    return { id: e.id, instanceStartDate: e.recurrenceRule ? e.startDate : undefined };
  }
  class ExpoCalendarEvent extends SharedObject {
    async update(details, nullable) {
      records.set(this, saveEvent({ ...details, ...target(this) }, spans.get(this), nullable));
    }
    async delete() {
      deleteEvent(target(this), spans.get(this));
      records.delete(this);
    }
    async openInCalendar(options) {
      return dialog('view', { ...target(this), ...options, id: current(this).id });
    }
    async editInCalendar() {
      return dialog('edit', target(this));
    }
    getOccurrenceSync(options) {
      requireAccess('calendar');
      const obj = wrap(
        ExpoCalendarEvent,
        eventAt(store.read(), current(this).id, options?.instanceStartDate ?? target(this).instanceStartDate),
      );
      spans.set(obj, options);
      return obj;
    }
    async getAttendees() {
      requireAccess('calendar');
      return (current(this).attendees || []).map((a) => wrap(ExpoCalendarAttendee, a));
    }
  }
  class ExpoCalendarReminder extends SharedObject {
    async update(details, nullable) {
      records.set(this, saveReminder({ ...details, id: current(this).id }, nullable));
    }
    async delete() {
      deleteReminder(current(this).id);
      records.delete(this);
    }
  }
  class ExpoCalendarAttendee extends SharedObject {}
  class ExpoCalendar extends SharedObject {
    constructor(id) {
      super();
      if (id != null) {
        const cal =
          (granted('calendarWriteOnly') && listCalendars('event', true).find((c) => c.id === id)) ||
          (granted('reminders') && listCalendars('reminder', true).find((c) => c.id === id));
        if (cal) records.set(this, cal);
      }
    }
    get sourceId() {
      return records.get(this)?.source.id ?? null;
    }
    async listEvents(from, to) {
      return listEvents([current(this, true).id], from, to).map((e) => wrap(ExpoCalendarEvent, e));
    }
    async createEvent(details, options) {
      const e = saveEvent(
        { ...details, id: undefined, calendarId: current(this, true).id },
        options,
        null,
        'calendarWriteOnly',
      );
      return wrap(ExpoCalendarEvent, granted('calendar') ? e : { ...e, calendarId: virtual.id });
    }
    async listReminders(from, to, status) {
      return reminders([current(this, true).id], from, to, status).map((r) => wrap(ExpoCalendarReminder, r));
    }
    async createReminder(details) {
      requireAccess('reminders');
      if (details?.title == null) fail('MissingParameterException', 'Missing parameter: title');
      return wrap(
        ExpoCalendarReminder,
        saveReminder({ ...details, id: undefined, calendarId: current(this, true).id }),
      );
    }
    async addEventWithForm(options) {
      requireAccess('calendarWriteOnly');
      return dialog('create', { ...options, calendarId: current(this, true).id });
    }
    async update(details) {
      requireAccess('calendar');
      records.set(this, saveCalendar({ ...details, id: current(this, true).id }));
    }
    async delete() {
      deleteCalendar(current(this, true).id);
      records.delete(this);
    }
  }
  const commonFields = [
    'id',
    'calendarId',
    'title',
    'location',
    'creationDate',
    'lastModifiedDate',
    'timeZone',
    'url',
    'notes',
    'alarms',
    'recurrenceRule',
    'startDate',
    'allDay',
  ];
  for (const [Type, fields] of [
    [ExpoCalendar, Object.keys(virtual)],
    [
      ExpoCalendarEvent,
      [...commonFields, 'endDate', 'originalStartDate', 'isDetached', 'availability', 'status', 'organizer'],
    ],
    [ExpoCalendarReminder, [...commonFields, 'dueDate', 'completionDate', 'completed']],
    [ExpoCalendarAttendee, ['name', 'role', 'type', 'status', 'isCurrentUser', 'url']],
  ]) {
    for (const key of fields)
      Object.defineProperty(Type.prototype, key, {
        get() {
          const row = records.get(this);
          if (!row || row[key] == null) return null;
          if (key === 'timeZone' || key === 'recurrenceRule') return serialize(row)[key];
          return typeof row[key] === 'object' ? clone(row[key]) : row[key];
        },
      });
  }
  const legacy = {
    getCalendarsAsync: async (type) => clone(listCalendars(type, false)),
    getDefaultCalendarAsync: async () => {
      requireAccess('calendar');
      return clone(defaultCal(store.read(), 'event'));
    },
    saveCalendarAsync: async (details) => saveCalendar(details ?? {}).id,
    deleteCalendarAsync: async (id) => deleteCalendar(id),
    getEventsAsync: async (from, to, ids) => listEvents(ids, from, to).map((e) => serialize(e)),
    getEventByIdAsync: async (id, when) => {
      requireAccess('calendar');
      return serialize(eventAt(store.read(), id, when));
    },
    saveEventAsync: async (event, opts) =>
      saveEvent(
        {
          title: '',
          location: '',
          notes: '',
          allDay: false,
          availability: 'notSupported',
          alarms: [],
          ...event,
        },
        opts,
      ).id,
    deleteEventAsync: async (event, opts) => deleteEvent(event, opts),
    getAttendeesForEventAsync: async (event) => {
      requireAccess('calendar');
      if (!event.id) fail('EventIdRequiredException', 'Event Id is required');
      return clone(store.read().events.find((e) => e.id === event.id)?.attendees || []);
    },
    getRemindersAsync: async (from, to, ids, status) => reminders(ids, from, to, status).map((r) => serialize(r, true)),
    getReminderByIdAsync: async (id) => {
      requireAccess('reminders');
      return serialize(find(store.read().reminders, id, 'Reminder'), true);
    },
    saveReminderAsync: async (details) => saveReminder(details ?? {}).id,
    deleteReminderAsync: async (id) => deleteReminder(id),
    getSourcesAsync: async () => [clone(source)],
    getSourceByIdAsync: async (id) => {
      if (id !== source.id) fail('SourceNotFoundException', 'Source with id ' + id + ' was not found');
      return clone(source);
    },
    getCalendarPermissionsAsync: async () => permission('calendar'),
    requestCalendarPermissionsAsync: async () => request('calendar'),
    getRemindersPermissionsAsync: async () => permission('reminders'),
    requestRemindersPermissionsAsync: async () => request('reminders'),
    createEventInCalendarAsync: async (e) => dialog('create', e),
    editEventInCalendarAsync: async (e) => dialog('edit', e),
    openEventInCalendarAsync: async (e) => dialog('view', e),
  };
  const next = {
    ExpoCalendar,
    ExpoCalendarEvent,
    ExpoCalendarReminder,
    ExpoCalendarAttendee,
    getDefaultCalendarSync() {
      requireAccess('calendarWriteOnly');
      return wrap(ExpoCalendar, granted('calendar') ? defaultCal(store.read(), 'event') : virtual);
    },
    getCalendars: async (type) => listCalendars(type, true).map((c) => wrap(ExpoCalendar, c)),
    getCalendarById: async (id) => {
      requireAccess('calendarWriteOnly');
      const visible = listCalendars('event', true).concat(granted('reminders') ? listCalendars('reminder', true) : []);
      return wrap(ExpoCalendar, find(visible, id, 'Calendar'));
    },
    createCalendar: async (details) => wrap(ExpoCalendar, saveCalendar({ ...details, id: undefined })),
    presentPicker: async () => {
      const rows = granted('calendar') ? listCalendars('event', true) : [];
      const labels = rows.map((c) =>
        rows.some((other) => other.id !== c.id && other.title === c.title) || c.title === 'Cancel'
          ? c.title + ' (' + c.id + ')'
          : c.title,
      );
      const selected = await ctx.panel('Choose Calendar', '', [...labels, 'Cancel']);
      return labels.includes(selected) ? wrap(ExpoCalendar, rows[labels.indexOf(selected)]) : null;
    },
    listEvents: async (ids, from, to) => listEvents(ids, from, to).map((e) => wrap(ExpoCalendarEvent, e)),
    getEventById: async (id) => {
      requireAccess('calendar');
      return wrap(ExpoCalendarEvent, eventAt(store.read(), id));
    },
    getReminderById: async (id) => {
      requireAccess('reminders');
      return wrap(ExpoCalendarReminder, find(store.read().reminders, id, 'Reminder'));
    },
    getSourcesSync: () => [clone(source)],
    getCalendarPermissions: async (write) => permission(write ? 'calendarWriteOnly' : 'calendar', true),
    requestCalendarPermissions: async (write) => request(write ? 'calendarWriteOnly' : 'calendar', true),
    getRemindersPermissions: async () => permission('reminders', true),
    requestRemindersPermissions: async () => request('reminders', true),
  };
  const entry = (name, methods) => ({
    name,
    methods,
    kind: 'expo',
    package: 'expo-calendar',
    status: 'implemented',
    permissions: ['calendar', 'calendarWriteOnly', 'reminders'],
  });
  function simulateCalendar(state, replay) {
    if (replay) return;
    try {
      const { reset, add = [], update = [], remove = [] } = state;
      if (![add, update, remove].every(Array.isArray)) throw new Error('Expected event operation arrays');
      const db = store.read();
      if (reset === true) db.events = [];
      const removed = new Set(remove);
      db.events = db.events.filter((event) => !removed.has(event.id));
      for (const [items, updating] of [[add, false], [update, true]]) {
        for (const item of items) {
          if (!item || typeof item.id !== 'string' || !item.id) throw new Error('Expected an event id');
          const existing = db.events.find((event) => event.id === item.id);
          if (Boolean(existing) !== updating || (!updating && /^event-\d+$/.test(item.id))) {
            throw new Error('Unexpected event id');
          }
          // External updates target the series record directly, including its attendees.
          const row = applyEvent(db, {
            ...item,
            id: existing?.id,
            calendarId: item.calendarId ?? existing?.calendarId ?? defaultCal(db, 'event').id,
            instanceStartDate: undefined,
          }, undefined, undefined, null);
          row.id = item.id;
          if (item.attendees !== undefined) {
            if (!Array.isArray(item.attendees) ||
              item.attendees.some((person) => !person || typeof person.name !== 'string')) {
              throw new Error('Expected attendee records');
            }
            row.attendees = clone(item.attendees);
          }
        }
      }
      store.write(db);
    } catch {
      h.log?.('OneSim: calendar simulation rejected an invalid event operation');
    }
  }
  return { entries: [entry('ExpoCalendar', legacy), entry('CalendarNext', next)], simulators: { calendar: simulateCalendar } };
};
