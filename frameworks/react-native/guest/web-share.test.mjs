import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, rmSync, writeFileSync, symlinkSync, readFileSync, existsSync, truncateSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL, fileURLToPath } from 'node:url';
import registry from './modules.js';
import browser from './web-browser.js';
import sharing from './sharing.js';
import filesystem from './filesystem.js';
import cookies from './auth-cookies.js';

function runtime(t, options = {}) {
  const dataDir = mkdtempSync(join(tmpdir(), 'web-share-'));
  t.after(() => rmSync(dataDir, { recursive: true, force: true }));
  const rt = { worklets: { modules: {} }, alerts: [], scheduleEmit() {}, manifest: { extra: { expoClient: {} } } };
  const cfg = { dataDir, platform: 'ios' }, events = [];
  const host = { node: { setImmediate, Headers }, cfg, sendEvent: (_, e) => events.push(e),
    expo: { SharedObject: class {}, NativeModule: class {}, SharedRef: class {} }, ...options };
  let id = 0;
  return { rt, host, cfg, events, boot: (native = true) => browser(rt, host, () => ++id, native) };
}
function tap(rt, text) {
  const p = rt.alerts.pop();
  const controls = p.layer.content.children.flatMap(child => child.children || [child]);
  const action = controls.find(c => c.label?.text === text).action;
  p.run.get(action)();
}
const later = () => new Promise(r => setImmediate(r));

test('browser validation, Unicode host, immediate lock, stacking, user and programmatic dismissal', async t => {
  const { rt, boot } = runtime(t), b = boot().methods;
  for (const u of ['', 'bad', 'javascript:void(0)', 'file:///tmp/x']) await assert.rejects(b.openBrowserAsync(u), /not valid/);
  const first = b.openBrowserAsync('https://例え.test/');
  assert.deepEqual(await b.openBrowserAsync('https://one.test'), { type: 'locked' });
  await later();
  const second = b.openBrowserAsync('http://two.test', { presentationStyle: 'pageSheet', dismissButtonStyle: 'close' });
  assert.equal(rt.alerts.length, 2);
  assert.equal(rt.alerts.at(-1).layer.kind, 'sheet');
  tap(rt, 'Close');
  assert.equal((await second).type, 'cancel');
  await assert.rejects(b.dismissBrowser(), /no web browser/);
  assert.equal(rt.alerts.length, 1);
  tap(rt, 'Done');
  assert.deepEqual(await first, { type: 'cancel' });
  const third = b.openBrowserAsync('https://user:password@private.test/');
  assert.match(JSON.stringify(rt.alerts[0].layer), /private.test/);
  assert.doesNotMatch(JSON.stringify(rt.alerts[0].layer), /user|password/);
  assert.deepEqual(await b.dismissBrowser(), { type: 'dismiss' });
  assert.deepEqual(await third, { type: 'dismiss' });
});

test('consent, cancellation, concurrent auth, replay and universal callback matching', async t => {
  const { rt, boot } = runtime(t), w = boot(false), b = w.methods;
  const pending = b.openAuthSessionAsync('https://login.test/', 'https://app.test/return', { preferUniversalLinks: true });
  const send = (navigate, replay = false) => w.simulate({ navigate }, replay);
  send('https://app.test/return');
  assert.equal(rt.alerts[0].layer.kind, 'sheet');
  await assert.rejects(b.openAuthSessionAsync('https://other.test'), /already open/);
  tap(rt, 'Continue');
  send('https://app.test/return', true);
  send('https://app.test/other');
  send('https://evil.test/return');
  assert.equal(rt.alerts.length, 1);
  send('https://app.test/return?code=synthetic');
  assert.deepEqual(await pending, { type: 'success', url: 'https://app.test/return?code=synthetic', error: null });
  const canceled = b.openAuthSessionAsync('https://login.test', null);
  tap(rt, 'Cancel');
  assert.deepEqual(await canceled, { type: 'cancel', url: null,
    error: 'The operation couldn’t be completed. (com.apple.AuthenticationServices.WebAuthenticationSession error 1.)' });
  const other = b.openAuthSessionAsync('https://login.test', null, { preferEphemeralSession: true });
  send('app://return');
  await b.dismissAuthSession();
  assert.deepEqual(await other, { type: 'dismiss' });
  await b.dismissAuthSession();
});

test('follow confines headers and cookies to the original origin and never fetches a custom callback', async t => {
  const requests = [], hops = [
    ['/next', 'id=synthetic; Path=/'], ['http://127.0.0.1:2/next'], ['http://127.0.0.1:1/back'], ['app://return?code=synthetic'],
  ];
  const { boot, events } = runtime(t, { nfetch: (url, init) => {
    requests.push({ url, headers: new Headers(init.headers) });
    const [to, cookie] = hops.shift();
    return Object.assign(Promise.resolve({ get: () => to, status: 302, headers: cookie ? [['set-cookie', cookie]] : [] }), { abort() {} });
  } });
  const w = boot();
  w.simulate({ follow: true }, true);
  const result = await w.methods.openAuthSessionAsync('http://127.0.0.1:1/start', 'APP://return', {
    preferEphemeralSession: true, additionalHeaderFields: { authorization: 'Bearer synthetic' },
  });
  assert.equal(result.type, 'success');
  assert.equal(requests.length, 4);
  assert.equal(requests[0].headers.get('authorization'), 'Bearer synthetic');
  assert.equal(requests[1].headers.get('cookie'), 'id=synthetic');
  for (const r of requests.slice(2)) assert.deepEqual([...r.headers], []);
  assert.doesNotMatch(JSON.stringify(events), /synthetic|Bearer|code=/);
});

test('credential-bearing auth URLs can open without being fetched', async t => {
  const requests = [];
  const { rt, boot } = runtime(t, { nfetch: url => { requests.push(url); } });
  const w = boot();
  w.simulate({ follow: true }, true);
  const auth = w.methods.openAuthSessionAsync('http://user:password@127.0.0.1:1/start', 'app://return',
    { preferEphemeralSession: true });
  await later();
  assert.deepEqual(requests, []);
  assert.doesNotMatch(JSON.stringify(rt.alerts[0].layer), /user|password/);
  tap(rt, 'Cancel');
  assert.equal((await auth).type, 'cancel');
});

test('loopback callback waits for the configured host, port, and path', async t => {
  const requests = [], hops = ['/login', 'http://127.0.0.1:2/cb', 'http://127.0.0.1:1/cb?code=synthetic'];
  const { boot } = runtime(t, { nfetch: url => {
    requests.push(url);
    const location = hops.shift();
    return Object.assign(Promise.resolve({ get: () => location, status: 302, headers: [] }), { abort() {} });
  } });
  const w = boot();
  w.simulate({ follow: true }, true);
  const result = await w.methods.openAuthSessionAsync('http://127.0.0.1:1/start', 'http://127.0.0.1:1/cb',
    { preferEphemeralSession: true });
  assert.equal(result.url, 'http://127.0.0.1:1/cb?code=synthetic');
  assert.deepEqual(requests, ['http://127.0.0.1:1/start', 'http://127.0.0.1:1/login', 'http://127.0.0.1:2/cb']);
});

test('cookie scope, expiry, persistent and ephemeral sessions', t => {
  const { cfg } = runtime(t), url = new URL('https://localhost:1/sso/start');
  const jar = cookies(cfg.dataDir, false);
  jar.store(url, 'session=one; Secure');
  jar.store(url, 'bad=two; Domain=other.invalid');
  assert.equal(cookies(cfg.dataDir, false).header(url), 'session=one');
  assert.equal(cookies(cfg.dataDir, true).header(url), '');
  for (const other of ['http://localhost:1/sso', 'https://localhost:2/sso', 'https://localhost:1/sso2']) assert.equal(jar.header(new URL(other)), '');
  jar.store(url, 'session=gone; Max-Age=0');
  assert.equal(jar.header(url), '');
});

test('file sandbox, staged Unicode name, empty files, overlapping shares, cleanup and incoming payloads on reload', async t => {
  const { rt, cfg, host } = runtime(t), files = filesystem(host);
  const sheets = [];
  const boot = () => sharing(rt, cfg, files, undefined, (o, _, resolve) => sheets.push({ o, resolve }));
  const w = boot(), dir = files.documentsPath, uri = p => pathToFileURL(p).href;
  const source = join(dir, 'שלום.文');
  writeFileSync(source, '');
  symlinkSync(cfg.dataDir, join(dir, 'alias'));
  for (const path of ['https://local/', uri(dir), uri(cfg.dataDir), uri(join(dir, 'missing')), uri(join(dir, 'alias', 'Documents', 'שלום.文'))]) {
    await assert.rejects(w.methods.shareAsync(path), /access/);
  }
  const p = w.methods.shareAsync(uri(source), { UTI: 'com.adobe.pdf', mimeType: 'image/png' });
  assert.equal(sheets[0].o.message, 'שלום.文.pdf');
  const staged = fileURLToPath(sheets[0].o.copyValue);
  assert.equal(readFileSync(staged).length, 0);
  const q = w.methods.shareAsync(uri(source));
  assert.ok(existsSync(staged));
  for (const sheet of sheets) sheet.resolve();
  assert.deepEqual(await Promise.all([p, q]), [null, null]);
  await assert.rejects(w.methods.shareAsync('bad'));
  assert.ok(!existsSync(staged));
  assert.throws(w.methods.getSharedPayloads, /app group/);
  rt.manifest.extra.expoClient.plugins = [['expo-sharing', { ios: { enabled: true, appGroupId: 'group.synthetic' } }]];
  const payloads = [{ value: uri(source), shareType: 'file', mimeType: 'application/octet-stream' }];
  w.simulate({ payloads }, false);
  const received = boot().methods.getSharedPayloads();
  assert.equal(received[0].shareType, 'file');
  assert.notEqual(received[0].value, payloads[0].value);
  assert.equal(readFileSync(fileURLToPath(received[0].value)).length, 0);
  assert.equal((await w.methods.getResolvedSharedPayloadsAsync())[0].contentSize, 0);
  for (const value of [null, uri(cfg.dataDir), uri(join(dir, 'missing'))]) {
    w.simulate({ payloads: [{ value, shareType: 'file' }] }, false);
    assert.deepEqual(w.methods.getSharedPayloads(), received);
  }
  w.methods.clearSharedPayloads();
  assert.ok(existsSync(source));
  assert.ok(!existsSync(fileURLToPath(received[0].value)));
  w.simulate({ payloads }, true);
  assert.deepEqual(w.methods.getSharedPayloads(), []);
});

test('file staging uses native preferred extensions and falls back when staging fails', async t => {
  const { rt, cfg, host } = runtime(t), files = filesystem(host);
  let sheet;
  const w = sharing(rt, cfg, files, undefined, (o, _, resolve) => { sheet = o; resolve(); });
  for (const [filename, options, expected] of [
    ['picture.jpg', { mimeType: 'image/jpeg' }, 'picture.jpg.jpeg'],
    ['picture.jpeg', { UTI: 'public.jpeg' }, 'picture.jpeg'],
    ['picture', { UTI: 'com.compuserve.gif', mimeType: 'image/jpeg' }, 'picture.gif'],
    ['data', { UTI: 'unknown.type', mimeType: 'text/csv' }, 'data.csv'],
    ['data', { mimeType: 'application/octet-stream' }, 'data'],
  ]) {
    const source = join(files.documentsPath, filename);
    writeFileSync(source, 'payload');
    const uri = pathToFileURL(source).href;
    await w.methods.shareAsync(uri, options);
    assert.equal(sheet.message, expected);
    assert.equal(readFileSync(fileURLToPath(sheet.copyValue), 'utf8'), 'payload');
    assert.equal(sheet.copyValue === uri, expected === filename);
    if (expected.endsWith('.jpeg')) assert.equal(sheet.filePreview.subtitle, 'JPEG Image · 7 bytes');
  }
  const cache = fileURLToPath(files.legacyConstants.cacheDirectory + 'expo-sharing-tmp');
  rmSync(cache, { recursive: true, force: true });
  writeFileSync(cache, 'occupied');
  const source = pathToFileURL(join(files.documentsPath, 'data')).href;
  await w.methods.shareAsync(source, { UTI: 'public.png' });
  assert.equal(sheet.message, 'data');
  assert.equal(sheet.copyValue, source);
});

test('file size descriptions use decimal units across size boundaries', async t => {
  const { rt, cfg, host } = runtime(t), files = filesystem(host);
  const source = join(files.documentsPath, 'file.txt');
  writeFileSync(source, '');
  let subtitle;
  const w = sharing(rt, cfg, files, undefined, ({ filePreview }, _, resolve) => { subtitle = filePreview.subtitle; resolve(); });
  for (const [size, label] of [[0, 'Zero KB'], [1, '1 byte'], [999, '999 bytes'], [1000, '1 KB'], [999999, '1 MB'], [5242880, '5.2 MB']]) {
    truncateSync(source, size);
    await w.methods.shareAsync(pathToFileURL(source).href);
    assert.equal(subtitle, 'Text Document · ' + label);
  }
});

test('iOS and Android registry routing', t => {
  const { rt, host } = runtime(t);
  const modules = platform => {
    host.cfg.platform = platform;
    const stub = new Proxy(rt, { get: (t, p) => t[p] ?? (() => ({})) });
    return new Map(registry(stub, host).list().map(e => [e.name, e.status]));
  };
  assert.equal(modules('ios').get('ShareModule'), undefined);
  assert.equal(modules('android').get('ShareModule'), 'unsupported');
  assert.equal(modules('android').get('ExpoSharing'), undefined);
  assert.equal(modules('android').get('ExpoWebBrowser'), 'unsupported');
});

test('RN data items, failed decode, empty text and activity exclusion', t => {
  const { rt, host, events } = runtime(t);
  const sheet = registry(rt, host).turbo.explicit('ActionSheetManager');
  let error;
  const show = (o, cb) => sheet.showShareActionSheetWithOptions(o, e => { error = e; }, cb);
  for (const url of ['data:text/plain', 'data:,%X', 'data:;base64,??']) {
    show({ url });
    assert.match(error.message, /decode/);
    assert.equal(rt.alerts.length, 0);
  }
  show({ message: '', url: 'data:application/octet-stream,%FF', excludedActivityTypes: ['com.apple.UIKit.activity.CopyToPasteboard'] });
  const p = rt.alerts.pop();
  assert.deepEqual(p.layer.items, ['', 'application/octet-stream · 1 bytes']);
  assert.equal(p.layer.copy, undefined);
  let result;
  show({ url: 'data:text/plain;base64,SGVsbG8=' }, (...args) => { result = args; });
  const q = rt.alerts.pop();
  q.run.get(q.layer.activities.Reminders)();
  assert.deepEqual(result, [true, 'com.apple.reminders.sharingextension']);
  assert.deepEqual(events[0].args, []);
  show({ message: 'Through Apps' }, (...args) => { result = args; });
  const more = rt.alerts.pop();
  more.run.get(more.layer.activities.More)();
  const apps = rt.alerts.pop();
  apps.run.get(apps.layer.actions.find(action => action.label.text === 'Reminders').action)();
  assert.deepEqual(result, [true, 'com.apple.reminders.sharingextension']);
  assert.deepEqual(events.slice(-2).map(e => [e.method, e.args]), [['More', []], ['Reminders', []]]);
});

test('browser navigation history and sharing retain the original pending session', async t => {
  const { rt, host } = runtime(t);
  let id = 0, shared;
  const w = browser(rt, host, () => ++id, true, url => { shared = url; });
  const pending = w.methods.openBrowserAsync('https://a.test/1');
  w.simulate({ navigate: 'https://b.test/2' });
  tap(rt, 'Back');
  tap(rt, 'Share link');
  assert.equal(shared, 'https://a.test/1');
  tap(rt, 'Forward');
  tap(rt, 'Share link');
  assert.equal(shared, 'https://b.test/2');
  tap(rt, 'Done');
  assert.equal((await pending).type, 'cancel');
});
