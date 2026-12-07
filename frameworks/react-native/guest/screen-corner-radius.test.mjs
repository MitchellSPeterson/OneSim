import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import createRegistry from './modules.js';
import screenCornerRadius from './screen-corner-radius.js';

const uniform = (r) => ({ topLeft: r, topRight: r, bottomLeft: r, bottomRight: r });
async function read(m) {
  return { radius: m.getCornerRadiusSync(), radii: m.getCornerRadiiSync(), radiusAsync: await m.getCornerRadius(), radiiAsync: await m.getCornerRadii() };
}

test('iOS returns the BezelKit points of the profile, on all four corners', async () => {
  // iPhone 18 Pro / 17 Pro (62), iPhone Duo inner screen (55), 16e / 17e (47.33), SE (0: in the table, so zeros, not null).
  for (const r of [62, 55, 53.33, 47.33, 41.5, 0]) {
    const m = screenCornerRadius({ android: false, radius: r, scale: 3 });
    assert.deepEqual(await read(m), { radius: r, radii: uniform(r), radiusAsync: r, radiiAsync: uniform(r) });
  }
});

test('Android converts through whole pixels to dp with two decimals, like CornerRadiiCalculator', async () => {
  // Pixel 10a profile: 34 dp at 2.625 -> RoundedCorner radius 89 px -> 33.9 dp.
  const m = screenCornerRadius({ android: true, radius: 34, scale: 2.625 });
  assert.deepEqual(await read(m), { radius: 33.9, radii: uniform(33.9), radiusAsync: 33.9, radiiAsync: uniform(33.9) });
  assert.equal(screenCornerRadius({ android: true, radius: 16, scale: 3 }).getCornerRadiusSync(), 16);
  assert.equal(screenCornerRadius({ android: true, radius: 10.4, scale: 2 }).getCornerRadiusSync(), 10.5); // 20.8 px -> 21 px
  assert.equal(screenCornerRadius.pxToDp(100, 3), 33.33);
  assert.equal(screenCornerRadius.pxToDp(1, 2.625), 0.38);
});

test('Android without rounded corners reports no corner: null everywhere', async () => {
  const m = screenCornerRadius({ android: true, radius: 0, scale: 2.625 });
  assert.deepEqual(await read(m), { radius: null, radii: null, radiusAsync: null, radiiAsync: null });
  // A radius under half a pixel rounds to a 0 px corner, still reported (getRoundedCorner returns it).
  assert.equal(screenCornerRadius({ android: true, radius: 0.1, scale: 2.625 }).getCornerRadiusSync(), 0);
});

test('an unknown device (no or invalid profile radius) returns null on both platforms', async () => {
  for (const android of [false, true]) {
    for (const radius of [null, undefined, NaN, Infinity, -1, '62']) {
      const m = screenCornerRadius({ android, radius, scale: 3 });
      assert.deepEqual(await read(m), { radius: null, radii: null, radiusAsync: null, radiiAsync: null }, `${android} ${String(radius)}`);
    }
  }
});

test('each call returns a fresh radii object; the async functions return promises', () => {
  const m = screenCornerRadius({ android: false, radius: 62, scale: 3 });
  const a = m.getCornerRadiiSync(), b = m.getCornerRadiiSync();
  assert.notEqual(a, b);
  a.topLeft = 1;
  assert.equal(m.getCornerRadiiSync().topLeft, 62);
  assert.ok(m.getCornerRadius() instanceof Promise);
  assert.ok(m.getCornerRadii() instanceof Promise);
});

function registry(t, platform, cornerRadius, scale) {
  const dataDir = mkdtempSync(join(tmpdir(), 'corner-radius-'));
  t.after(() => rmSync(dataDir, { recursive: true, force: true }));
  const unsupportedCalls = [];
  // list() builds every entry's methods; runtime hooks other modules need are stubs here.
  const rt = new Proxy({ worklets: { modules: {} }, guard: (fn) => fn, rootProps: {}, scheduleEmit() {} }, { get: (o, p) => o[p] ?? (() => ({})) });
  const native = createRegistry(rt, {
    cfg: { dataDir, platform, scale, cornerRadius },
    expo: { SharedObject: EventEmitter, SharedRef: EventEmitter, NativeModule: EventEmitter },
    unsupported: (module, method) => { unsupportedCalls.push(`${module}.${method}`); return new Error(`${module}.${method} unavailable`); },
    log() {},
  });
  return { native, unsupportedCalls };
}

test('registry: ExpoScreenCornerRadius answers from the session profile on iOS and Android', async (t) => {
  const ios = registry(t, 'ios', 62, 3).native;
  const m = ios.expoModules.ExpoScreenCornerRadius;
  assert.equal(m.__expo_module_name__, 'ExpoScreenCornerRadius');
  assert.equal(m.getCornerRadiusSync(), 62);
  assert.deepEqual(await m.getCornerRadii(), uniform(62));
  const entry = ios.list().find((e) => e.name === 'ExpoScreenCornerRadius');
  assert.equal(entry.package, 'expo-screen-corner-radius');
  assert.equal(entry.status, 'simulated');
  assert.deepEqual(entry.methods.sort(), ['getCornerRadii', 'getCornerRadiiSync', 'getCornerRadius', 'getCornerRadiusSync']);

  const android = registry(t, 'android', 34, 2.625).native.expoModules.ExpoScreenCornerRadius;
  assert.deepEqual(android.getCornerRadiiSync(), uniform(33.9));
  assert.equal(await android.getCornerRadius(), 33.9);

  assert.equal(registry(t, 'ios', null, 3).native.expoModules.ExpoScreenCornerRadius.getCornerRadiiSync(), null);
});

test('registry: a method the real module does not have is diagnosed', (t) => {
  const { native, unsupportedCalls } = registry(t, 'ios', 62, 3);
  assert.throws(() => native.expoModules.ExpoScreenCornerRadius.getBezelPath(), /unavailable/);
  assert.deepEqual(unsupportedCalls, ['ExpoScreenCornerRadius.getBezelPath']);
});
