// End-to-end through the unmodified SDK 58 hooks, Metro asset resolver and Fabric view.
import assert from 'node:assert/strict';
import { join } from 'node:path';
import { readFileSync } from 'node:fs';
import { root, run, startHost, startMetro, walk } from './lib.mjs';
const port = Number(process.argv[2]) || 8235;
const startupTimeout = 60_000;
run(async () => {
  await startMetro(join(root, 'examples/expo-playback'), port);
  const h = startHost({ SIMCORE_METRO_URL: 'http://localhost:' + port, SIMCORE_HMR: '0' });
  // A cold Metro bundle and the first AVFoundation probe have separate startup costs.
  await h.until(() => h.text.includes('Reference tone'), 'playback app mounted', startupTimeout);
  await h.until(() => h.text.includes('Ready · 0.0 / 4.0 s'), 'asset loaded', startupTimeout);
  h.tap('Seek 1 s');
  await h.until(() => h.text.includes('Ready · 1.0 / 4.0 s'), 'audio seek event');
  h.tap('Play');
  await h.until(() => /Ready · [23]\./.test(h.text), 'audio advances');
  h.tap('Video');
  await h.until(() => h.text.includes('Frame ready · contain'), 'first decoded frame');
  function pixels() {
    let file;
    walk(h.tree, n => { if (n.component === 'ViewManagerAdapter_ExpoVideo_VideoView') file = n.props.__simcoreImage?.path; });
    return file ? readFileSync(file) : null;
  }
  const first = pixels();
  assert.ok(first);
  h.tap('Seek 2 s');
  await h.until(() => pixels() && !pixels().equals(first), 'new video frame after seek');
  h.tap('Cover');
  await h.until(() => h.text.includes('Frame ready · cover'), 'contentFit');
  assert.deepEqual(h.errors, []);
  const url = 'http://localhost:' + port;
  const verify = startHost({ SIMCORE_METRO_URL: url, SIMCORE_BUNDLE_URL: url + '/verify.bundle?platform=ios&dev=true&minify=false' });
  const checked = () => /Playback checks (passed|failed)/.test(verify.text);
  await verify.until(() => verify.text.includes('Checking') || checked(), 'verification app mounted', startupTimeout);
  await verify.until(checked, 'stock SDK recorder, stream, thumbnails and fullscreen', startupTimeout);
  assert.match(verify.text, /Playback checks passed/);
  assert.deepEqual(verify.errors, []);
  console.log('ok: SDK audio status, playback, seek and decoded SDK VideoView frames');
}, 180_000);
