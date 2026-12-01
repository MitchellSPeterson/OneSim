import test from 'node:test';
import assert from 'node:assert/strict';
import { compileTrigger } from './trigger-calendar.js';
const now = Date.parse('2029-12-31T23:59:30Z');
const next = (t, zone = 'UTC') => compileTrigger(t, now, zone).due;
test('interval bounds, millisecond precision, date truncation and long delays', () => {
  for (const seconds of [0, -1, NaN, Infinity]) assert.throws(() => next({ type: 'timeInterval', seconds }));
  assert.throws(() => next({ type: 'timeInterval', seconds: 59, repeats: true }));
  for (const seconds of [0.25, 60, 3e6, Number.MAX_SAFE_INTEGER])
    assert.equal(next({ type: 'timeInterval', seconds }), now + seconds * 1000);
  assert.equal(next({ type: 'date', timestamp: now + 1999 }), now + 1000);
  assert.throws(() => next({ type: 'date', timestamp: now + 999 }));
});
test('recurring triggers and ISO calendar components', () => {
  for (const [fields, expected] of [
    [{ type: 'daily', hour: 0, minute: 0 }, '2030-01-01'],
    [{ type: 'weekly', weekday: 1, hour: 0, minute: 0 }, '2030-01-06'],
    [{ type: 'monthly', day: 31, hour: 0, minute: 0 }, '2030-01-31'],
    [{ type: 'yearly', month: 1, day: 29, hour: 0, minute: 0 }, '2032-02-29'],
    [{ type: 'calendar', year: 2030, month: 4, weekday: 2, weekdayOrdinal: 2 }, '2030-04-08'],
    [{ type: 'calendar', year: 2030, weekOfYear: 3, weekday: 2 }, '2030-01-14'],
  ])
    assert.equal(next(fields), Date.parse(expected));
  assert.equal(next({ type: 'calendar', year: 2031, month: 2, day: 29 }), Date.parse('2031-03-01T23:59:30Z'));
  assert.equal(next({ type: 'calendar', day: 32 }), null);
  assert.equal(compileTrigger(
    { type: 'calendar', year: 2027, weekOfYear: 1, weekday: 1, hour: 0, minute: 0, second: 0 },
    Date.UTC(2026, 11, 20), 'UTC',
  ).due, Date.UTC(2027, 0, 10));
});
test('named zones and daylight saving', () => {
  const fields = { type: 'calendar', year: 2030, month: 1, day: 3, hour: 12 };
  for (const [timezone, expected] of [
    ['Asia/Kolkata', '2030-01-03T06:30Z'],
    ['Pacific/Kiritimati', '2030-01-02T22:00Z'],
  ])
    assert.equal(next({ ...fields, timezone }), Date.parse(expected));
  assert.equal(
    next({ ...fields, month: 11, day: 3, hour: 1, minute: 30, timezone: 'America/New_York' }),
    Date.parse('2030-11-03T05:30Z'),
  );
});

test('partial absolute dates and impossible-date rollover preserve the native wall clock', () => {
  assert.equal(next({ type: 'calendar', year: 2030 }), Date.UTC(2030, 0, 1));
  assert.equal(next({ type: 'calendar', month: 2 }), Date.UTC(2030, 1, 1));
  // Dispatch ran at 20:30:04 in New York on the 27.2 simulator.
  const result = compileTrigger(
    { type: 'calendar', year: 2030, month: 2, day: 30, timezone: 'America/New_York' },
    Date.UTC(2026, 11, 1, 1, 30, 4),
  );
  assert.equal(result.due, 1898645404000);
  assert.equal(compileTrigger({ type: 'calendar', month: 13 }).due, null);
  assert.equal(next({ type: 'calendar', weekOfMonth: 2, weekday: 2, month: 1, year: 2030 }), Date.UTC(2030, 0, 7));
});
