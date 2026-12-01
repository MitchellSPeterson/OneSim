import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, rmSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { tmpdir } from 'node:os';
import { randomUUID } from 'node:crypto';
import notifications from './notifications.js';
import { compileTrigger } from './trigger-calendar.js';

class Emitter {
  listeners = new Map();
  addListener(name, fn) {
    if (!this.listeners.has(name)) this.listeners.set(name, new Set());
    const set = this.listeners.get(name);
    set.add(fn);
    return { remove: () => set.delete(fn) };
  }
  listenerCount(name) {
    return this.listeners.get(name)?.size ?? 0;
  }
  emit(name, v) {
    for (const fn of this.listeners.get(name) ?? []) fn(v);
  }
}
function session(t) {
  const dataDir = mkdtempSync(join(tmpdir(), 'onesim-notifications-'));
  t.after(() => rmSync(dataDir, { recursive: true, force: true }));
  return function boot(
    plugins = ['expo-background-task', ['expo-notifications', { enableBackgroundRemoteNotifications: true }]],
  ) {
    const timers = new Map(),
      events = [],
      mods = {};
    let seq = 0;
    const rt = {
      alerts: [],
      appState: 'active',
      manifest: { extra: { expoClient: { plugins } } },
      scheduleEmit() {},
      setAppState(s) {
        this.appState = s;
      },
    };
    const node = {
      randomUUID,
      setImmediate,
      setTimeout(fn, delay) {
        timers.set(++seq, { fn, delay });
        return seq;
      },
      clearTimeout(id) {
        timers.delete(id);
      },
    };
    const center = notifications(
      rt,
      {
        node,
        cfg: { dataDir },
        sendEvent: (name, data) => events.push({ name, data }),
        unsupported: () => Error('APNs unavailable'),
      },
      (name) => mods[name],
      () => ++seq,
    );
    for (const e of center.entries) mods[e.name] = Object.assign(new Emitter(), e.methods, e.constants);
    return {
      rt,
      mods,
      timers,
      events,
      center,
      sim: center.simulators.notifications,
      worker: center.simulators.backgroundtask,
      sched: mods.ExpoNotificationScheduler,
      presenter: mods.ExpoNotificationPresenter,
      perm: mods.ExpoNotificationPermissionsModule,
      handler: mods.ExpoNotificationsHandlerModule,
      emitter: mods.ExpoNotificationsEmitter,
      badge: mods.ExpoBadgeModule,
      tasks: mods.ExpoTaskManager,
      bg: mods.ExpoBackgroundTask,
    };
  };
}
const interval = { type: 'timeInterval', seconds: 3600, repeats: false };
test('settings, concurrent and interrupted prompts, provisional, denied and entitlement fields', async (t) => {
  const boot = session(t),
    s = boot();
  assert.equal((await s.perm.getPermissionsAsync()).ios.allowsAlert, null);
  assert.equal(await s.badge.setBadgeCountAsync(-1), false);
  await assert.rejects(s.sched.scheduleNotificationAsync('x', {}, null), {
    code: 'ERR_NOTIFICATIONS_FAILED_TO_SCHEDULE',
  });
  const asks = [s.perm.requestPermissionsAsync({ allowBadge: true }), s.perm.requestPermissionsAsync()];
  assert.equal(s.rt.alerts.length, 1);
  assert.equal((await boot().perm.getPermissionsAsync()).ios.status, 0);
  Array.from(s.rt.alerts.pop().run.values())[1]();
  const [a, b] = await Promise.all(asks);
  assert.deepEqual(a, b);
  assert.equal(a.ios.allowsAlert, false);
  const repeat = await s.perm.requestPermissionsAsync({ allowAlert: true, allowSound: true, provideAppNotificationSettings: true });
  assert.deepEqual(repeat, a);
  await assert.rejects(s.badge.setBadgeCountAsync(-1), { code: 'ERR_UNEXPECTED' });
  assert.equal(await s.badge.setBadgeCountAsync(0), true);
  s.sim({ authorization: 'notDetermined' });
  const provisional = await s.perm.requestPermissionsAsync({
    allowProvisional: true,
    allowAlert: true,
    allowBadge: true,
    allowSound: true,
  });
  assert.equal(provisional.status, 'undetermined');
  assert.equal(provisional.ios.status, 3);
  assert.equal(provisional.ios.allowsBadge, false);
  assert.equal(provisional.ios.allowsDisplayInNotificationCenter, true);
  const upgrade = s.perm.requestPermissionsAsync();
  Array.from(s.rt.alerts.pop().run.values())[0]();
  assert.equal((await upgrade).status, 'denied');
  assert.equal((await s.perm.requestPermissionsAsync()).canAskAgain, false);
  assert.deepEqual(s.rt.alerts, []);
  s.sim({ authorization: 'ephemeral', settings: { allowsBadge: true, allowsPreviews: 2 } });
  assert.equal((await boot().perm.getPermissionsAsync()).ios.allowsPreviews, 2);
});
test('latest 64, rapid replacement, Unicode and structured data, long timers, cancel and reload', async (t) => {
  const boot = session(t),
    s = boot();
  s.sim({ authorization: 'authorized' });
  const c = { title: '📫 שלום', data: { text: 'ع'.repeat(10000), nested: [{ a: [1, true] }] } };
  for (let i = 0; i < 1000; i++) await s.sched.scheduleNotificationAsync(String(i), i === 999 ? c : {}, interval);
  const pending = await boot().sched.getAllScheduledNotificationsAsync();
  assert.equal(pending.length, 64);
  assert.equal(pending[0].identifier, '936');
  assert.deepEqual(pending.at(-1).content.data, c.data);
  await s.sched.scheduleNotificationAsync('999', { title: 'new' }, interval);
  assert.equal((await s.sched.getAllScheduledNotificationsAsync()).length, 64);
  await s.sched.cancelScheduledNotificationAsync('999');
  s.sim({ fire: '999' });
  assert.deepEqual(await s.presenter.getPresentedNotificationsAsync(), []);
  await s.sched.cancelAllScheduledNotificationsAsync();
  assert.equal(s.timers.size, 0);
  await s.sched.scheduleNotificationAsync('', {}, { ...interval, seconds: Number.MAX_SAFE_INTEGER });
  assert.equal([...s.timers.values()][0].delay, 2147483647);
  await s.sched.cancelAllScheduledNotificationsAsync();
  await s.sched.scheduleNotificationAsync('repeat', {}, { ...interval, repeats: true });
  s.sim({ fire: 'next' });
  assert.equal((await s.sched.getAllScheduledNotificationsAsync()).length, 1);
  await s.sched.cancelAllScheduledNotificationsAsync();
  assert.equal(s.timers.size, 0);
});
test('handler timeout, presentation choices, repeat handler replacement, recovery and replay', async (t) => {
  const boot = session(t),
    s = boot();
  s.sim({ authorization: 'authorized' });
  let received = 0,
    timeouts = 0;
  s.emitter.addListener('onDidReceiveNotification', () => received++);
  await s.sched.scheduleNotificationAsync('r', { badge: 5 }, { ...interval, repeats: true });
  s.sim({ fire: 'r' });
  assert.equal(received, 1);
  assert.deepEqual(await s.presenter.getPresentedNotificationsAsync(), []);
  s.handler.addListener('onHandleNotification', () => {});
  s.handler.addListener('onHandleNotificationTimeout', () => timeouts++);
  s.sim({ fire: 'r' });
  s.sim({ fire: 'r' });
  assert.equal(received, 3);
  [...s.timers.values()].find((x) => x.delay === 3000).fn();
  assert.equal(timeouts, 1);
  assert.equal(await s.badge.getBadgeCountAsync(), 5);
  await assert.rejects(s.handler.handleNotificationAsync('r', {}), { code: 'ERR_NOTIFICATION_HANDLED' });
  await s.presenter.dismissAllNotificationsAsync();
  assert.equal(s.rt.alerts.length, 0);
  s.sim({ fire: 'next' });
  const loaded = boot();
  assert.equal((await loaded.presenter.getPresentedNotificationsAsync()).length, 1);
  loaded.sim({ respond: { id: 'r' } }, true);
  assert.equal(loaded.emitter.getLastNotificationResponse(), null);
  loaded.sim({ respond: { id: 'r' } });
  assert.equal(loaded.emitter.getLastNotificationResponse().notification.request.identifier, 'r');
  loaded.emitter.clearLastNotificationResponse();
  assert.equal(loaded.emitter.getLastNotificationResponse(), null);
});
test('category banner gestures, editable replies, removal, legacy behavior and badge settings', async (t) => {
  const s = session(t)();
  s.sim({ authorization: 'authorized' });
  const cat = s.mods.ExpoNotificationCategoriesModule;
  const a = {
    identifier: 'reply',
    buttonTitle: 'Reply',
    textInput: { submitButtonTitle: 'Send', placeholder: 'Message' },
    options: { opensAppToForeground: true },
  };
  await cat.setNotificationCategoryAsync('chat', [a], { customDismissAction: true });
  await s.sched.scheduleNotificationAsync('message', { categoryIdentifier: 'chat', body: 'hello' }, null);
  s.rt.appState = 'background';
  s.sim({ fire: 'message' });
  const banner = s.rt.alerts[0];
  const gesture = (phase, time, y) =>
    s.center.gesture({
      targets: [{ key: 'notification#' + banner.layer.action }],
      points: [[25, y]],
      time,
      phase,
    });
  gesture('start', 0, 100);
  gesture('move', 600, 100);
  gesture('end', 650, 100);
  const field = banner.layer.content.children.find((c) => c.kind === 'text_field');
  assert.equal(field.placeholder, 'Message');
  s.center.input(field.field, 'مرحبا 🌿');
  banner.run.get(banner.layer.content.children.find((c) => c.label?.text === 'Send').action)();
  assert.equal(s.emitter.getLastNotificationResponse().userText, 'مرحبا 🌿');
  assert.equal(s.rt.appState, 'active');
  assert.equal(await cat.deleteNotificationCategoryAsync('chat'), true);
  assert.equal(await cat.deleteNotificationCategoryAsync('chat'), false);
  const subscription = s.handler.addListener('onHandleNotification', ({ id }) =>
    s.handler.handleNotificationAsync(id, { shouldShowAlert: true }),
  );
  await s.sched.scheduleNotificationAsync('message', {}, null);
  s.sim({ fire: 'message' });
  const key = 'notification#' + s.rt.alerts[0].layer.action;
  for (const [phase, y] of [
    ['start', 100],
    ['move', 65],
  ])
    s.center.gesture({ targets: [{ key }], points: [[10, y]], phase, time: 0 });
  assert.equal(s.rt.alerts.length, 0);
  assert.equal((await s.presenter.getPresentedNotificationsAsync()).length, 1);
  subscription.remove();
});
test('background mode gates, task metadata, overdue worker, expiration and transformed remote payloads', async (t) => {
  const boot = session(t),
    none = boot([]);
  await assert.rejects(none.bg.registerTaskAsync('missing', {}), { code: 'BackgroundTasksNotConfigured' });
  await assert.rejects(none.mods.ExpoBackgroundNotificationTasksModule.registerTaskAsync('remote'), {
    code: 'E_BACKGROUND_REMOTE_NOTIFICATIONS_DISABLED',
  });
  const s = boot(),
    seen = [];
  await Promise.all([
    s.bg.registerTaskAsync('refresh', { minimumInterval: 720 }),
    s.bg.registerTaskAsync('refresh', { minimumInterval: 0 }),
  ]);
  const remote = s.mods.ExpoBackgroundNotificationTasksModule;
  await remote.registerTaskAsync('remote');
  await assert.rejects(remote.unregisterTaskAsync('refresh'), { code: 'E_INVALID_TASK_CONSUMER' });
  await assert.rejects(s.tasks.unregisterTaskAsync('absent'), { code: 'E_TASK_NOT_FOUND' });
  assert.deepEqual(await s.tasks.getTaskOptionsAsync('refresh'), { minimumInterval: 0 });
  s.worker({ run: 'due' }); // queued until listener installation
  s.tasks.addListener(s.tasks.EVENT_NAME, (e) => seen.push(e));
  await new Promise(setImmediate);
  assert.deepEqual(
    seen.map((e) => e.executionInfo.taskName),
    ['refresh'],
  );
  s.worker({ run: 'now', expire: true });
  assert.equal(s.events.at(-1).data.result, 'failed');
  s.worker({ run: 'now' }, true);
  assert.equal(seen.length, 1);
  s.worker({ status: 'restricted' });
  assert.equal(await s.bg.getStatusAsync(), 1);
  const aps = { 'content-available': 1, alert: 'hello', category: 'mail', 'thread-id': 'chat' };
  s.sim({ push: { aps, body: { user: 'عبد' } } });
  assert.deepEqual(seen.at(-1).data, {
    aps,
    notification: 'hello',
    data: { categoryId: 'mail', threadIdentifier: 'chat', body: { user: 'عبد' }, dataString: '{"user":"عبد"}' },
  });
  await s.tasks.notifyTaskFinishedAsync('remote', { eventId: seen.at(-1).executionInfo.eventId, result: 0 });
  assert.equal(s.events.at(-1).data.result, 'newData');
  await s.tasks.unregisterAllTasksAsync();
  assert.deepEqual(await boot().tasks.getRegisteredTasksAsync(), []);
});
test('installation identity, replacement token rejection and server registration survive reload', async (t) => {
  const boot = session(t),
    s = boot(),
    manager = s.mods.ExpoPushTokenManager;
  const calls = [manager.getDevicePushTokenAsync(), manager.getDevicePushTokenAsync()];
  const results = await Promise.allSettled(calls);
  assert.equal(results[0].reason.code, 'E_PROMISE_REPLACED');
  assert.match(results[1].reason.message, /APNs/);
  const server = s.mods.NotificationsServerRegistrationModule;
  const id = await server.getInstallationIdAsync();
  await server.setRegistrationInfoAsync('user-🔔');
  const loaded = boot().mods.NotificationsServerRegistrationModule;
  assert.equal(await loaded.getInstallationIdAsync(), id);
  assert.equal(await loaded.getRegistrationInfoAsync(), 'user-🔔');
});
for (const folder of ['', 'ios27/'])
  test('pinned native calendar and authorization oracle ' + (folder || 'ios26'), async (t) => {
    const oracle = JSON.parse(
      readFileSync(
        new URL('../../../tests/fixtures/' + folder + 'rn-notifications-ios/oracle.json', import.meta.url),
      ),
    );
    const s = session(t)();
    s.sim({ authorization: 'authorized' });
    assert.deepEqual(await s.perm.getPermissionsAsync(), oracle.permissions);
    for (const [k, c] of Object.entries({
      empty: {},
      gap: { year: 2030, month: 3, day: 10, hour: 2, minute: 30 },
      fold: { year: 2030, month: 11, day: 3, hour: 1, minute: 30 },
      ordinal: { year: 2030, month: 4, weekday: 2, weekdayOrdinal: 2 },
      week: { year: 2030, weekOfYear: 3, weekday: 2 },
    }))
      assert.equal(
        compileTrigger({ type: 'calendar', timezone: 'America/New_York', ...c }, Date.UTC(2026, 10, 30)).due,
        oracle[k],
      );
  });

test('reloading an unfinished worker reports failure and re-arms its next request', async (t) => {
  const boot = session(t),
    s = boot();
  await s.bg.registerTaskAsync('pending', { minimumInterval: 1 });
  s.worker({ run: 'now' });
  const fresh = boot();
  assert.equal(fresh.events.length, 1);
  assert.equal(fresh.events[0].data.taskName, 'pending');
  assert.equal(fresh.events[0].data.result, 'failed');
  assert.equal(await fresh.tasks.isTaskRegisteredAsync('pending'), true);
  assert.equal(boot().events.length, 0);
});
