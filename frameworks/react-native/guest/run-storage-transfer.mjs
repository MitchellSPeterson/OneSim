import assert from 'node:assert/strict';
import { once } from 'node:events';
import { createServer } from 'node:http';
import { join } from 'node:path';
import { onCleanup, root, run, startHost, startMetro } from './lib.mjs';

const port = Number(process.argv[2]) || 8232;
run(async () => {
  const payload = Buffer.from([0, 255, 10]);
  let uploads = 0;
  const server = createServer(async (req, res) => {
    if (req.url === '/download' && req.headers['x-onesim-probe'] === 'download') {
      res.writeHead(200, { 'Content-Type': 'application/octet-stream', 'Content-Disposition': 'attachment; filename="binary.bin"' });
      return res.end(payload);
    }
    if (req.url === '/upload' && req.method === 'PUT') {
      const chunks = [];
      for await (const chunk of req) chunks.push(chunk);
      if (Buffer.concat(chunks).equals(payload)) {
        uploads += 1;
        res.writeHead(201);
        return res.end('uploaded');
      }
    }
    res.writeHead(400);
    res.end('unexpected request');
  }).listen(0, '127.0.0.1');
  onCleanup(() => server.close());
  await once(server, 'listening');
  await startMetro(join(root, 'examples/expo-modules'), port);
  const host = startHost({
    SIMCORE_BUNDLE_URL: `http://localhost:${port}/storage-transfer.bundle?platform=ios&dev=true&minify=false`,
    SIMCORE_LAUNCH_URL: `http://127.0.0.1:${server.address().port}`,
    SIMCORE_HMR: '0',
  });
  const waitForProbe = async (marker) => {
    await host.until(() => host.stderr.includes(marker) || host.stderr.includes('storage transfer failed') || host.errors.length, marker);
    assert.doesNotMatch(host.stderr, /storage transfer failed/);
    assert.deepEqual(host.errors, []);
    assert.ok(host.stderr.includes(marker));
  };
  await waitForProbe('OneSim storage transfer ready');
  assert.equal(uploads, 1);
  host.send({ type: 'reload' });
  await waitForProbe('OneSim storage transfer reloaded');
  assert.equal(uploads, 1);
  console.log('ok: Expo SQLite and file transfer through Metro, including session reload');
}, 120000);
