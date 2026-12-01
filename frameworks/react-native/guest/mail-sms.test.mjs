import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL, fileURLToPath } from 'node:url';
import mailSms from './mail-sms.js';
import common from './comm-common.js';
import createRegistry from './modules.js';

function fixture(t, config = {}) {
  const dataDir = mkdtempSync(join(tmpdir(), 'onesim-comm-'));
  t.after(() => rmSync(dataDir, { recursive: true, force: true }));
  const rt = { alerts: [], scheduleEmit() {}, manifest: { extra: { expoClient: config } } };
  const events = [];
  const h = { cfg: { dataDir }, sendEvent: (...args) => events.push(args) };
  let seq = 0;
  const newContext = () =>
    common.createContext(
      rt,
      h,
      { local: fileURLToPath },
      null,
      () => ++seq,
      (code, message) => Object.assign(new Error(message), { code }),
    );
  const ctx = newContext();
  const { entries, simulators } = mailSms(rt, h, ctx);
  const button = (choice) => {
    const { layer, run } = rt.alerts.pop();
    const id = choice ? layer.content.child.children.find((n) => n.label?.text === choice).action : layer.dismiss;
    run.get(id)();
  };
  return {
    rt,
    ctx,
    dataDir,
    newContext,
    button,
    events,
    ...simulators,
    mailAPI: entries[0].methods,
    smsAPI: entries[1].methods,
  };
}

test('unavailable services, declared installed clients and native exception names', async (t) => {
  const f = fixture(t, { ios: { infoPlist: { LSApplicationQueriesSchemes: ['message', 'ms-outlook'] } } });
  assert.equal(await f.mailAPI.isAvailableAsync(), false);
  assert.equal(await f.smsAPI.isAvailableAsync(), false);
  for (const attachments of [5, [5], [{ uri: 1, mimeType: 'text/plain', filename: 'note.txt' }]]) {
    await assert.rejects(f.smsAPI.sendSMSAsync(['1'], 'x', { attachments }), { code: 'ERR_ARGUMENT_CAST' });
  }
  for (const release of ['', 'ios27/']) {
    const url = new URL(
      '../../../tests/fixtures/' + release + 'rn-communication-ios/oracle-before.json',
      import.meta.url,
    );
    const oracle = JSON.parse(readFileSync(url, 'utf8'));
    await assert.rejects(f.mailAPI.composeAsync({}), oracle.mailUnavailable);
    await assert.rejects(f.mailAPI.composeAsync({ recipients: 123 }), { code: 'ERR_ARGUMENT_CAST' });
    await assert.rejects(f.smsAPI.sendSMSAsync([], '', {}), oracle.smsUnavailable);
  }
  f.mail({ clients: ['not-a-client://', 'ms-outlook://', 'message://'] });
  assert.deepEqual(
    f.mailAPI.getClients().map((c) => c.label),
    ['Apple Mail', 'Outlook'],
  );
  assert.equal(common.errorCode('SendingFailedException<Error>'), 'ERR_SENDING_FAILED');
});

test('draft editing, attachments, save, delete, dismissal and single flight', async (t) => {
  const f = fixture(t);
  f.mail({ available: true });
  f.sms({ available: true });
  const uri = pathToFileURL(join(f.dataDir, 'אב.txt')).href;
  await assert.rejects(f.mailAPI.composeAsync({ attachments: [uri] }), { code: 'ERR_FILE_SYSTEM_READ_PERMISSION' });
  await assert.rejects(
    f.smsAPI.sendSMSAsync([], '', { attachments: [{ uri, mimeType: 'text/plain', filename: 'אב.txt' }] }),
    { code: 'ERR_S_MS_FILE' },
  );
  writeFileSync(fileURLToPath(uri), 'hello');
  await assert.rejects(f.mailAPI.composeAsync(null), { code: 'ERR_ARGUMENT_CAST' });
  const addresses = Array.from({ length: 10000 }, (_, i) => i + '@example.invalid');
  const body = 'אב🌿'.repeat(262144);
  const draft = f.mailAPI.composeAsync({ recipients: addresses, body, attachments: [uri] });
  await assert.rejects(f.mailAPI.composeAsync({}), { code: 'ERR_OPERATION_IN_PROGRESS' });
  const fields = f.rt.alerts[0].layer.content.child.children.filter((v) => v.kind === 'text_field');
  f.ctx.input(fields[3].field, 'שלום');
  f.button('Send');
  assert.deepEqual(await draft, { status: 'sent' });
  assert.equal(f.events[0][1].args[0].subject, 'שלום');
  assert.deepEqual(f.events[0][1].args[0].recipients, addresses);
  assert.equal(f.events[0][1].args[0].body, body);
  for (const [action, status] of [
    ['Save Draft', 'saved'],
    ['Delete Draft', 'cancelled'],
  ]) {
    const result = f.mailAPI.composeAsync({ isHtml: true, body: '<b>test</b>' });
    f.button('Cancel');
    await Promise.resolve();
    f.button(action);
    assert.deepEqual(await result, { status });
  }
  const closed = f.mailAPI.composeAsync({});
  f.button();
  assert.deepEqual(await closed, { status: 'cancelled' });
  for (const action of ['Cancel', 'Send']) {
    const result = f.smsAPI.sendSMSAsync([], '', {
      attachments: [{ uri, mimeType: 'text/plain', filename: 'אב.txt' }],
    });
    await assert.rejects(f.smsAPI.sendSMSAsync([], ''), { code: 'ERR_S_MS_PENDING' });
    f.button(action);
    assert.deepEqual(await result, { result: action === 'Send' ? 'sent' : 'cancelled' });
  }
  f.sms({ result: 'failed' });
  const failedSMS = f.smsAPI.sendSMSAsync([], '');
  f.button('Send');
  await assert.rejects(failedSMS, { code: 'ERR_S_MS_SENDING', message: /^User's attempt/ });
  f.mail({ result: 'failed' });
  const failedMail = f.mailAPI.composeAsync({});
  f.button('Send');
  await assert.rejects(failedMail, { code: 'ERR_SENDING_FAILED', message: /^Something went wrong/ });
  assert.equal(f.events.length, 2);
});
test('permissions share in-flight requests, persist decisions and distinguish missing plist keys', async (t) => {
  const f = fixture(t, { plugins: ['expo-contacts', ['expo-calendar', { writeOnlyAccess: true }]] });
  assert.equal(f.ctx.permission('calendar').status, 'denied');
  assert.equal(f.ctx.permission('calendarWriteOnly').status, 'undetermined');
  const p = f.ctx.requestPermission('contacts');
  assert.equal(p, f.ctx.requestPermission('contacts'));
  f.button('Continue');
  await Promise.resolve();
  f.button('Allow Limited Access');
  assert.deepEqual(await p, {
    status: 'granted',
    granted: true,
    accessPrivileges: 'limited',
    expires: 'never',
    canAskAgain: true,
  });
  assert.deepEqual(f.newContext().permission('contacts'), await p);
  f.ctx.setPermission('contacts', 'denied');
  assert.equal((await f.ctx.requestPermission('contacts')).canAskAgain, false);
  assert.equal(f.rt.alerts.length, 0);
});

test('contact prompt dismissal settles both steps and calendar denial applies to both scopes', async t => {
  const f = fixture(t, { plugins: ['expo-contacts', 'expo-calendar'] });
  const closed = f.ctx.requestPermission('contacts');
  f.button();
  assert.equal((await closed).status, 'undetermined');
  const closedChooser = f.ctx.requestPermission('contacts');
  f.button('Continue');
  await Promise.resolve();
  f.button();
  assert.equal((await closedChooser).status, 'undetermined');
  const denied = f.ctx.requestPermission('contacts');
  f.button("Don't Allow");
  assert.equal((await denied).status, 'denied');
  const full = f.ctx.requestPermission('calendar');
  const write = f.ctx.requestPermission('calendarWriteOnly');
  assert.equal(f.rt.alerts.length, 1);
  f.button("Don't Allow");
  for (const result of await Promise.all([full, write])) assert.equal(result.status, 'denied');
  assert.equal(f.newContext().permission('calendarWriteOnly').status, 'denied');
});

test('ActionSheetIOS dismissal cannot strand communication permission or compose', async t => {
  const f = fixture(t, { plugins: ['expo-contacts'] });
  const rt = { ...f.rt, worklets: { modules: {} } };
  const h = {
    cfg: { dataDir: f.dataDir, platform: 'ios' },
    node: { setImmediate },
    log() {},
    sendEvent() {},
    expo: { SharedObject: class {}, NativeModule: class {}, SharedRef: class {} },
  };
  const native = createRegistry(rt, h);
  const actionSheet = native.turbo.explicit('ActionSheetManager');
  const dismiss = () => {
    const panel = rt.alerts.at(-1);
    actionSheet.dismissActionSheet();
    assert.equal(rt.alerts.at(-1), panel);
    f.button();
  };
  const pending = native.expoModules.ExpoContacts.requestPermissionsAsync();
  dismiss();
  assert.equal((await pending).status, 'undetermined');
  native.simulate('mail', { available: true });
  const compose = native.expoModules.ExpoMailComposer.composeAsync({});
  dismiss();
  assert.deepEqual(await compose, { status: 'cancelled' });
});
