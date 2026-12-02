// End-to-end through the unmodified SDK 58 hooks, Metro asset resolver and Fabric view.
import assert from 'node:assert/strict';
import { join } from 'node:path';
import { readFileSync } from 'node:fs';
import { root, run, startHost, startMetro, walk } from './lib.mjs';
const port = Number(process.argv[2]) || 8235;
run(async () => {
  await startMetro(join(root, 'examples/expo-playback'), port);
  const h = startHost({ SIMCORE_METRO_URL: 'http://localhost:' + port, SIMCORE_HMR: '0' });
  await h.until(() => h.text.includes('Ready · 0.0 / 4.0 s'), 'asset loaded');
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
  await verify.until(() => /Playback checks (passed|failed)/.test(verify.text), 'stock SDK recorder, stream, thumbnails and fullscreen');
  assert.match(verify.text, /Playback checks passed/);
  assert.deepEqual(verify.errors, []);
  console.log('ok: SDK audio status, playback, seek and decoded SDK VideoView frames');
}, 90000);
