import assert from 'node:assert/strict';
import { join } from 'node:path';
import { execFileSync } from 'node:child_process';
import { root, run, startHost, startMetro, onesimBin } from './lib.mjs';

run(async () => {
  const port = Number(process.argv[2]) || 8254;
  await startMetro(join(root, 'examples/expo-notifications'), port);
  const host = startHost({ SIMCORE_METRO_URL: 'http://localhost:' + port, SIMCORE_HMR: '0' });
  const see = (text) => host.until(() => host.text.includes(text), text);
  const click = async (name, result) => {
    host.tap(name);
    await see(result);
  };
  await see('Ready');
  await click('Permissions', 'Access · undetermined');
  host.tap('Request');
  await host.until(() => host.layers?.[0]?.kind === 'notificationPermission', 'permission prompt');
  host.send({
    type: 'action',
    id: host.layers[0].content.children.at(-1).children.find((a) => a.label.text === 'Allow').action,
  });
  await see('Access · granted');
  await click('Schedule', 'Scheduled · Evening edition');
  await click('Category', 'Edition action · Read now');
  await click('Register', 'Registered · true');
  host.send({ type: 'simulate', module: 'backgroundtask', state: { run: 'now' } });
  await host.until(() => host.stderr.includes('Dispatch task executed'), 'task callback');
  host.send({ type: 'simulate', module: 'notifications', state: { fire: 'dispatch-edition' } });
  await host.until(() => host.layers.some((l) => l.kind === 'banner'), 'notification banner');
  host.send({ type: 'action', id: host.layers.find((l) => l.kind === 'banner').action });
  await see('Opened · Evening edition');
  const executions = host.events.filter((e) => e.name === 'task.finished').length;
  assert.equal(executions, 1);
  host.send({ type: 'reload' });
  await see('Ready');
  await click('Permissions', 'Access · granted');
  await click('Delivered', 'In notification center · 0');
  assert.equal(host.events.filter((e) => e.name === 'task.finished').length, executions);
  // The freshly mounted app reads the cold response without receiving a duplicate listener event.
  const responseEvents = () => host.stderr.match(/Dispatch response event/g)?.length ?? 0;
  const previousCount = responseEvents();
  await click('Deliver', 'Sent · Evening edition');
  await host.until(() => host.layers.some((l) => l.kind === 'banner'), 'immediate notification');
  host.send({
    type: 'simulate',
    module: 'notifications',
    state: { respond: { id: 'dispatch-now', launch: true } },
  });
  await see('Opened · Evening edition');
  host.send({ type: 'simulate', module: 'backgroundtask', state: { run: 'now', launch: 'background' } });
  await host.until(
    () => host.events.filter((e) => e.name === 'task.finished').length === executions + 1,
    'headless task execution',
  );
  host.send({ type: 'scene_phase', phase: 'active' });
  await see('Ready');
  assert.equal(responseEvents(), previousCount);
  assert.deepEqual(host.errors, []);
  // Exercise hit testing and gesture dispatch through the host renderer.
  const inspect = (...interactions) =>
    execFileSync(
      onesimBin(),
      [
        'expo',
        '--url',
        'http://localhost:' + port,
        '--click',
        'Request',
        '--click',
        'Allow',
        '--click',
        'Category',
        '--click',
        'Deliver',
        ...interactions,
        '--inspect',
      ],
      { encoding: 'utf8', timeout: 45000 },
    );
  assert.match(inspect('--long-press', '35,90', '--click', 'Read now'), /Opened · Evening edition/);
  assert.match(
    inspect('--long-press', '35,90', '--click', 'Your reply', '--type', 'مرحبا 🌿', '--click', 'Send'),
    /Reply · مرحبا 🌿/,
  );
  assert.match(inspect('--drag', '35,90,0,-45', '--click', 'Delivered'), /In notification center · 1/);
  console.log('ok: notifications, permission, task callback, banner, response and reload through Expo');
}, 120000);
