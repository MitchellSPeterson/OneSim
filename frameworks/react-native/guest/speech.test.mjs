import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import speech from './speech.js';

function fixture() {
  const timers = new Map(), events = [];
  let serial = 0;
  const f = { listener: () => {} };
  const { entries, simulators } = speech({}, { node: {
    setTimeout(fn) { timers.set(++serial, fn); return serial; }, clearTimeout(id) { timers.delete(id); },
  } }, {
    coded: (code, message) => Object.assign(new Error(message), { code }),
    emitOn(module, event, data) { assert.equal(module, 'ExpoSpeech'); const name = event.split('speaking')[1]; events.push([name, data]); f.listener(name, data); },
  });
  return Object.assign(f, { api: entries[0].methods, simulate: simulators.speech, events, timers,
    tick() { const [id, fn] = timers.entries().next().value; timers.delete(id); fn(); },
    drain() { while (timers.size) this.tick(); },
  });
}

test('FIFO, UTF-16 offsets, empty, default language fallback, and silent iOS options', async () => {
  const f = fixture();
  f.simulate({ instant: true });
  await f.api.speak('a', '😀 Hi مرحبا', { language: 'invalid!', rate: 0, pitch: 2, volume: -1, useApplicationAudioSession: false });
  await f.api.speak('b', '', null);
  f.drain();
  assert.deepEqual(f.events, [
    ['Started', { id: 'a' }], ['WillSayNextString', { id: 'a', charIndex: 3, charLength: 2 }],
    ['WillSayNextString', { id: 'a', charIndex: 6, charLength: 5 }], ['Done', { id: 'a' }],
    ['Started', { id: 'b' }], ['Done', { id: 'b' }],
  ]);
  assert.equal(await f.api.isSpeaking(), false);
});

test('huge utterance yields, pause survives re-entry and stopping clears the queue', async () => {
  const f = fixture();
  f.simulate({ instant: true });
  await f.api.speak('huge', 'word '.repeat(200_000));
  await f.api.speak('queued', 'no');
  f.tick();
  assert.ok(f.events.length > 1 && f.events.length <= 65);
  assert.equal(f.timers.size, 1);
  f.listener = name => { if (name === 'WillSayNextString') f.api.pause(); };
  f.tick();
  assert.equal(await f.api.isSpeaking(), true);
  assert.equal(f.timers.size, 0);
  f.listener = () => { f.listener = () => {}; f.api.stop(); };
  await f.api.resume();
  f.tick();
  assert.deepEqual(f.events.slice(-2), [['Stopped', { id: 'huge' }], ['Stopped', { id: 'queued' }]]);
  assert.equal(await f.api.isSpeaking(), false);
  assert.equal(f.timers.size, 0);
  await f.api.stop();
  await f.api.resume();
  assert.equal(f.timers.size, 0);
});

test('native oracle voice identifiers, isolated results and invalid input', async () => {
  const f = fixture();
  const voices = await f.api.getVoices();
  for (const release of ['', 'ios27/']) {
    const url = new URL('../../../tests/fixtures/' + release + 'rn-communication-ios/oracle-before.json', import.meta.url);
    assert.deepEqual(voices, JSON.parse(readFileSync(url, 'utf8')).voices);
  }
  assert.equal(voices.length, 68);
  assert.equal(voices[0].identifier, 'com.apple.voice.super-compact.en-US.Samantha');
  await f.api.speak('yes', 'ok', { voice: voices[0].identifier, volume: 2 });
  voices[0].identifier = 'overwritten';
  await assert.rejects(f.api.speak('no', 'bad', { voice: voices[0].identifier }), { code: 'ERR_INVALID_VOICE' });
  await assert.rejects(f.api.speak('no', null), TypeError);
  await f.api.stop();
  await f.api.pause();
  await f.api.speak('next', 'word');
  f.drain();
  assert.deepEqual(f.events.at(-1), ['Done', { id: 'next' }]);
});
