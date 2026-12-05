import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import calendarModule from './calendar.js';
import common from './comm-common.js';

function fixture(t, config = { plugins: ['expo-calendar'] }) {
  const dataDir = mkdtempSync(join(tmpdir(), 'onesim-calendar-'));
  t.after(() => rmSync(dataDir, { recursive: true, force: true }));
  const rt = { manifest: { extra: { expoClient: config } } },
    h = { expo: { SharedObject: class {} }, cfg: { dataDir } };
  function load() {
    const ctx = common.createContext(rt, h, null, null, null, (code, message) =>
      Object.assign(Error(message), { code }),
    );
    const { entries, simulators } = calendarModule(rt, h, ctx);
    return { next: entries[1].methods, legacy: entries[0].methods, ctx, simulate: simulators.calendar };
  }
  const first = load();
  function grant() {
    for (const key of ['calendar', 'reminders']) first.ctx.setPermission(key, 'granted');
  }
  return { ...first, load, grant };
}
const day = 86400000;
const sample = {
  title: 'شمس 🌞',
  startDate: '2024-03-08T14:00:00.000Z',
  endDate: '2024-03-08T15:00:00.000Z',
  timeZone: 'America/New_York',
};

test('permissions, virtual write-only calendar, upgrade and missing usage descriptions', async (t) => {
  const { next, legacy, ctx } = fixture(t);
  assert.equal((await next.getCalendarPermissions()).status, 'undetermined');
  assert.throws(() => next.getDefaultCalendarSync(), { code: 'ERR_MISSING_PERMISSIONS' });
  ctx.setPermission('calendarWriteOnly', 'granted');
  assert.equal((await next.getCalendarPermissions(true)).canAskAgain, false);
  assert.equal((await next.getCalendarPermissions()).status, 'denied');
  const [virtual] = await next.getCalendars('event');
  const event = await virtual.createEvent(sample);
  await assert.rejects(event.update({ title: 'private' }), { code: 'ERR_MISSING_PERMISSIONS' });
  await assert.rejects(virtual.listEvents(0, Date.now()), { code: 'ERR_MISSING_PERMISSIONS' });
  await assert.rejects(legacy.getDefaultCalendarAsync(), { code: 'ERR_MISSING_PERMISSIONS' });
  await assert.rejects(next.getCalendars(), { code: 'ERR_MISSING_PERMISSIONS' });
  ctx.setPermission('calendar', 'granted');
  assert.equal((await next.getEventById(event.id)).title, sample.title);
  ctx.setPermission('reminders', 'denied');
  await assert.rejects(next.getCalendars('reminder'), { code: 'ERR_MISSING_PERMISSIONS' });
  const missing = fixture(t, { ios: { infoPlist: { NSCalendarsWriteOnlyAccessUsageDescription: 'Add' } } });
  assert.equal((await missing.legacy.getCalendarPermissionsAsync()).status, 'denied');
  await assert.rejects(missing.next.requestCalendarPermissions(), /NSCalendarsFullAccessUsageDescription/);
  assert.equal((await missing.next.getCalendarPermissions(true)).status, 'undetermined');
});

test('daily wall clock across DST, detached edits, split future count, deletes and reload', async (t) => {
  const { next, legacy, grant, load } = fixture(t);
  grant();
  const cal = next.getDefaultCalendarSync(),
    start = Date.parse(sample.startDate);
  const series = await cal.createEvent({ ...sample, recurrenceRule: { frequency: 'daily', occurrence: 6 } });
  const events = await cal.listEvents(start, start + 7 * day);
  assert.equal(events.length, 6);
  assert.equal(events[2].startDate, '2024-03-10T13:00:00.000Z');
  const detached = series.getOccurrenceSync({ instanceStartDate: events[1].startDate });
  await detached.update({ title: 'עברית', location: '🍉' });
  assert.equal(detached.isDetached, true);
  await detached.update({}, ['location']);
  assert.equal(detached.location, null);
  const future = series.getOccurrenceSync({ instanceStartDate: events[3].startDate, futureEvents: true });
  await future.update({ title: 'later' });
  const restored = await load().legacy.getEventsAsync(start, start + 7 * day, []);
  assert.deepEqual(
    restored.map((e) => e.title),
    [sample.title, 'עברית', sample.title, 'later', 'later', 'later'],
  );
  await legacy.deleteEventAsync({ id: future.id, instanceStartDate: events[4].startDate }, { futureEvents: true });
  assert.equal((await cal.listEvents(start, start + 7 * day)).length, 4);
  await assert.rejects(legacy.getEventByIdAsync(series.id, events[1].startDate), { code: 'ERR_EVENT_NOT_FOUND' });
  assert.deepEqual(await series.getAttendees(), []);
  await legacy.deleteEventAsync({ id: series.id, instanceStartDate: events[1].startDate });
  await legacy.deleteEventAsync({ id: series.id, instanceStartDate: new Date(start + 20 * day).toISOString() });
  assert.equal((await cal.listEvents(start, start + 7 * day)).length, 4);
});

test('monthly last weekday, yearly leap day and a long unbounded collection', async (t) => {
  const { next, grant } = fixture(t);
  grant();
  const cal = next.getDefaultCalendarSync();
  const start = Date.UTC(2000, 0, 31, 12);
  const details = { startDate: start, endDate: start + 3600000, timeZone: 'UTC' };
  await cal.createEvent({
    ...details,
    recurrenceRule: {
      frequency: 'monthly',
      occurrence: 4,
      daysOfTheWeek: [2, 3, 4, 5, 6].map((dayOfTheWeek) => ({ dayOfTheWeek })),
      setPositions: [-1],
    },
  });
  assert.deepEqual(
    (await cal.listEvents(start, start + 150 * day)).map((e) => e.startDate.slice(0, 10)),
    ['2000-01-31', '2000-02-29', '2000-03-31', '2000-04-28'],
  );
  const leap = Date.UTC(2000, 1, 29, 12);
  const cal2 = await next.createCalendar({ entityType: 'event', title: 'leap' });
  await cal2.createEvent({
    ...details,
    startDate: leap,
    endDate: leap + 1,
    recurrenceRule: { frequency: 'yearly', occurrence: 3 },
  });
  assert.deepEqual(
    (await cal2.listEvents(leap, Date.UTC(2010, 0))).map((e) => e.startDate.slice(0, 10)),
    ['2000-02-29', '2004-02-29', '2008-02-29'],
  );
  await cal2.createEvent({ ...details, recurrenceRule: { frequency: 'daily', interval: -1 } });
  assert.equal((await cal2.listEvents(start, start + 5001 * day)).length, 5004);
});

test('calendar and reminder CRUD, status filters, empty range, alarms and invalid input', async (t) => {
  const { next, legacy, grant, load } = fixture(t);
  grant();
  const cal = await next.createCalendar({ entityType: 'reminder', title: 'תזכורות', color: 0xff112233 });
  assert.equal(cal.color, '#112233');
  assert.equal(cal.sourceId, (await legacy.getSourcesAsync())[0].id);
  assert.equal((await next.getCalendarById(cal.id)).title, 'תזכורות');
  await assert.rejects(cal.createEvent(sample), { code: 'ERR_INVALID_CALENDAR_TYPE' });
  await assert.rejects(cal.createReminder({ title: 'repeat', recurrenceRule: { frequency: 'weekly' } }), {
    code: 'ERR_DUE_DATE_REQUIRED',
  });
  const r = await cal.createReminder({ title: '', dueDate: 0, notes: '🌷', alarms: [{}, { relativeOffset: -15 }] });
  assert.deepEqual(r.alarms, [{ relativeOffset: -15 }]);
  assert.equal((await cal.listReminders(1, null, 'incomplete')).length, 0);
  assert.equal((await cal.listReminders(1, null, null)).length, 1);
  await r.update({ completed: true, completionDate: 10 }, ['notes']);
  assert.equal(r.notes, null);
  assert.equal((await cal.listReminders(0, 10, 'completed'))[0].id, r.id);
  await assert.rejects(cal.listReminders(null, null, 'unknown'), /valid reminder status/);
  assert.equal((await load().legacy.getReminderByIdAsync(r.id)).completed, true);
  await r.delete();
  await assert.rejects(next.getReminderById('missing'), { code: 'ERR_REMINDER_NOT_FOUND' });
  await cal.update({ title: 'Renamed' });
  await cal.delete();
  await assert.rejects(cal.listReminders(), { code: 'ERR_CALENDAR_NO_LONGER_EXISTS' });
  const events = next.getDefaultCalendarSync();
  await assert.rejects(events.createEvent({ ...sample, timeZone: 'Bad/Zone' }), { code: 'ERR_INVALID_TIME_ZONE' });
  await assert.rejects(events.createEvent({ ...sample, startDate: 'bad' }), { code: 'ERR_INVALID_DATE_FORMAT' });
  await assert.rejects(legacy.saveEventAsync({}), { code: 'ERR_CALENDAR_ID_REQUIRED' });
  await assert.rejects(legacy.getSourceByIdAsync('invalid'), { code: 'ERR_SOURCE_NOT_FOUND' });
  assert.deepEqual(await next.listEvents([], 0, 0), []);
});

test('edit, view, picker, cancel, delete, overlap and permission-independent creation', async (t) => {
  const { next, legacy, ctx, grant } = fixture(t);
  let finish;
  ctx.panel = (title, message, choices, rows) =>
    new Promise((resolve) => {
      rows[0].value = 'Edited';
      finish = resolve;
    });
  const pending = legacy.createEventInCalendarAsync(sample);
  await assert.rejects(legacy.createEventInCalendarAsync({}), { code: 'ERR_EVENT_DIALOG_IN_PROGRESS' });
  finish('Add');
  const result = await pending;
  grant();
  assert.equal((await next.getEventById(result.id)).title, 'Edited');
  ctx.panel = async () => 'Calendar';
  assert.equal((await next.presentPicker()).id, next.getDefaultCalendarSync().id);
  ctx.panel = async () => 'Cancel';
  assert.equal(await next.presentPicker(), null);
  assert.deepEqual(await legacy.editEventInCalendarAsync(result), { action: 'canceled', id: null });
  ctx.panel = async () => 'Done';
  assert.deepEqual(await legacy.openEventInCalendarAsync(result), { action: 'done' });
  ctx.panel = async () => 'Delete';
  assert.deepEqual(await legacy.editEventInCalendarAsync(result), { action: 'deleted', id: null });
  await assert.rejects(next.getEventById(result.id), { code: 'ERR_EVENT_NOT_FOUND' });
});

test('weekly interval, inclusive recurrence end, negative dates and future exclusions', async (t) => {
  const { next, grant } = fixture(t);
  grant();
  const cal = next.getDefaultCalendarSync();
  const monday = Date.UTC(1969, 11, 1, 12);
  const series = await cal.createEvent({
    title: 'Weekly',
    startDate: monday,
    endDate: monday,
    timeZone: 'UTC',
    recurrenceRule: {
      frequency: 'weekly',
      interval: 2,
      daysOfTheWeek: [{ dayOfTheWeek: 2 }, { dayOfTheWeek: 4 }],
      endDate: monday + 30 * day,
    },
  });
  const events = await cal.listEvents(monday, monday + 50 * day);
  assert.deepEqual(
    events.map((e) => (Date.parse(e.startDate) - monday) / day),
    [0, 2, 14, 16, 28, 30],
  );
  await events[4].delete();
  const split = series.getOccurrenceSync({ instanceStartDate: events[2].startDate, futureEvents: true });
  await split.update({ title: 'Later' });
  const list = await cal.listEvents(monday, monday + 50 * day);
  assert.deepEqual(
    list.map((e) => (Date.parse(e.startDate) - monday) / day),
    [0, 2, 14, 16, 30],
  );
  assert.deepEqual(
    list.map((e) => e.title),
    ['Weekly', 'Weekly', 'Later', 'Later', 'Later'],
  );
});

test('read-only imported attendees and repeating reminders survive reload', async (t) => {
  const { next, ctx, grant, load } = fixture(t);
  grant();
  const e = await next.getDefaultCalendarSync().createEvent(sample);
  const store = ctx.store('calendar.json', {}),
    db = store.read();
  const participant = {
    name: 'אור',
    role: 'required',
    status: 'accepted',
    type: 'person',
    url: 'mailto:user@example.invalid',
    isCurrentUser: false,
  };
  db.events[0].attendees = [participant];
  store.write(db);
  assert.deepEqual(await load().legacy.getAttendeesForEventAsync({ id: e.id }), [participant]);
  const [person] = await (await next.getEventById(e.id)).getAttendees();
  assert.ok(person instanceof next.ExpoCalendarAttendee);
  assert.equal(person.name, participant.name);
  assert.equal(person.update, undefined);
  const [rem] = await next.getCalendars('reminder');
  await assert.rejects(rem.createReminder({}), { code: 'ERR_MISSING_PARAMETER' });
  const r = await rem.createReminder({
    title: 'Repeat',
    dueDate: sample.startDate,
    timeZone: 'America/New_York',
    recurrenceRule: { frequency: 'daily', occurrence: 3 },
  });
  await r.update({ completed: true });
  const [second] = await rem.listReminders(null, null, 'incomplete');
  assert.equal(second.dueDate, '2024-03-09T14:00:00.000Z');
  await second.update({ completed: true });
  const [third] = await rem.listReminders(null, null, 'incomplete');
  assert.equal(third.dueDate, '2024-03-10T13:00:00.000Z');
  await third.update({ completed: true });
  assert.deepEqual(await rem.listReminders(null, null, 'incomplete'), []);
  assert.equal((await load().legacy.getRemindersAsync(null, null, [], 'completed')).length, 3);
});

test('all-day durations span local midnights across a fall DST fold', async (t) => {
  const { next, grant } = fixture(t);
  grant();
  const cal = next.getDefaultCalendarSync();
  await cal.createEvent({
    title: 'multi-day',
    allDay: true,
    startDate: '2024-11-01T04:00:00.000Z',
    endDate: '2024-11-02T04:00:00.000Z',
    timeZone: 'America/New_York',
    recurrenceRule: { frequency: 'daily', occurrence: 5 },
  });
  const [row] = await cal.listEvents('2024-11-04T04:30:00.000Z', '2024-11-04T04:45:00.000Z');
  assert.equal(row.startDate, '2024-11-03T04:00:00.000Z');
  assert.equal(row.endDate, '2024-11-04T05:00:00.000Z');
});

test('host event imports are atomic, persist across reload, and allow local attendee responses', async t => {
  const { legacy, simulate, load, grant, ctx } = fixture(t);
  const id = 'external-visit';
  const event = { ...sample, id, attendees: [{ name: 'Atlas', isCurrentUser: true, status: 'pending' }] };
  simulate({ add: [event, { ...event, id: 'broken', startDate: 'invalid' }] });
  grant();
  await assert.rejects(legacy.getEventByIdAsync(id), { code: 'ERR_EVENT_NOT_FOUND' });
  simulate({ add: [event] }, true);
  await assert.rejects(legacy.getEventByIdAsync(id), { code: 'ERR_EVENT_NOT_FOUND' });
  simulate({ add: [event] });
  assert.equal((await legacy.getAttendeesForEventAsync({ id }))[0].status, 'pending');
  ctx.panel = async (_title, _message, actions) => {
    assert.ok(actions.includes('Maybe'));
    return 'Maybe';
  };
  assert.deepEqual(await legacy.openEventInCalendarAsync({ id }), { action: 'responded' });
  simulate({ update: [{ id, title: 'Updated' }] });
  assert.equal((await load().legacy.getEventByIdAsync(id)).title, 'Updated');
  assert.equal((await load().legacy.getAttendeesForEventAsync({ id }))[0].status, 'tentative');
  simulate({ update: [{ id, title: 'Discarded' }, { id: 'missing' }] });
  assert.equal((await legacy.getEventByIdAsync(id)).title, 'Updated');
  simulate({ remove: [id] });
  await assert.rejects(legacy.getEventByIdAsync(id), { code: 'ERR_EVENT_NOT_FOUND' });
  simulate({ add: [event] });
  simulate({ reset: true });
  await assert.rejects(legacy.getEventByIdAsync(id), { code: 'ERR_EVENT_NOT_FOUND' });
});
