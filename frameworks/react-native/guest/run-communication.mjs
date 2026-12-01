import assert from 'node:assert/strict';
import { join } from 'node:path';
import { root, run, startHost, startMetro } from './lib.mjs';

run(async () => {
  const port = Number(process.argv[2]) || 8259;
  await startMetro(join(root, 'examples/expo-communication'), port);
  const host = startHost({ SIMCORE_METRO_URL: 'http://localhost:' + port, SIMCORE_HMR: '0' });
  const see = (text) => host.until(() => host.text.includes(text), text);
  async function click(label, result) {
    host.tap(label);
    await see(result);
  }
  async function button(label) {
    const find = () => host.layers?.at(-1)?.content.child?.children?.find((c) => c.label?.text === label);
    await host.until(() => !!find(), label);
    host.send({ type: 'action', id: find().action });
  }
  await see('Correspondence');
  await click('Mail', 'Availability');
  await click('Availability', 'Mail unavailable');
  await click('Compose', 'ERR_CANNOT_SEND_MAIL');
  host.send({ type: 'simulate', module: 'mail', state: { available: true } });
  host.tap('Compose');
  await button('Cancel');
  await button('Save Draft');
  await see('saved');
  await click('Back', 'Correspondence');
  await click('SMS', 'Availability');
  host.send({ type: 'simulate', module: 'sms', state: { available: true } });
  host.tap('Compose');
  await button('Send');
  await see('sent');
  const sent = host.events.filter((e) => e.name === 'module.called' && e.detail.module === 'ExpoSMS');
  assert.deepEqual(sent[0].detail.args, [['2025550142'], 'The atlas is ready.', {}]);
  await click('Back', 'Correspondence');
  await click('Contacts', 'Test contact');
  host.tap('Request');
  await button('Continue');
  await button('Allow Full Access');
  await see('granted');
  await click('Test contact', 'Atlas Example');
  await click('Back', 'Correspondence');
  await click('Calendar', 'Test event');
  host.tap('Request');
  await button('Allow');
  await see('granted');
  await click('Test event', 'OneSim atlas review');
  await click('Back', 'Correspondence');
  await click('Speech', 'Speak');
  await click('Speak', 'Reading complete');
  await click('Back', 'Correspondence');
  await click('Print', 'To file');
  await click('To file', 'Pages · 1');
  await click('Back', 'Correspondence');
  await click('Oracle', 'Oracle complete');
  assert.match(host.stderr, /Correspondence oracle nextContact "Atlas"/);
  assert.match(host.stderr, /Correspondence oracle nextEvent "OneSim atlas review"/);
  assert.deepEqual(host.errors, []);
  console.log('ok: six pinned Expo packages through Metro and the guest wire');
}, 150000);
