import assert from 'node:assert/strict';
import test from 'node:test';
import { EventEmitter } from 'node:events';
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { randomUUID } from 'node:crypto';
import playback from './playback.js';
import backendFactory from './playback-backend.js';
import filesystem from './filesystem.js';

class SharedObject extends EventEmitter { release() {} }
const info = { path: '/tone', duration: 4, availableAudioTracks: [], availableVideoTracks: [], availableSubtitleTracks: [] };
const tick = () => new Promise(resolve => setImmediate(resolve));
function setup(t, probe = async () => info) {
  const dir = mkdtempSync(join(tmpdir(), 'playback-'));
  let clock = 0, permission = 'undetermined';
  const timers = new Map();
  const later = (fn, delay, repeat) => { const id = {}; timers.set(id, { fn, at: clock + delay, repeat }); return id; };
  const h = { cfg: { dataDir: dir }, log() {}, unsupported: (_, method) => Error(method), expo: { SharedObject, SharedRef: SharedObject },
    node: { AbortController, randomUUID, performance: { now: () => clock }, setTimeout: (f, d) => later(f, d, 0), clearTimeout: id => timers.delete(id),
      setInterval: (f, d) => later(f, d, d), clearInterval: id => timers.delete(id) } };
  const files = filesystem(h, null);
  const api = playback({ scheduleEmit() {} }, h, { ImageRef: SharedObject }, {
    files, get: () => ({ granted: permission === 'granted' }), ask: () => ({ granted: (permission = permission === 'denied' ? permission : 'granted') === 'granted' }),
  }, { probe, dispose() {}, retire() {}, releaseFrame() {}, cacheSize: () => 0, trimCache() {}, setCacheLimit() {} });
  t.after(() => { api.dispose(); rmSync(dir, { recursive: true, force: true }); });
  function advance(ms) {
    const end = clock + ms;
    while (timers.size) {
      const [id, timer] = [...timers].sort((a, b) => a[1].at - b[1].at)[0];
      if (timer.at > end) break;
      clock = timer.at;
      if (timer.repeat) timer.at += timer.repeat; else timers.delete(id);
      timer.fn();
    }
    clock = end;
  }
  return { audio: api.entries[0].methods, video: api.entries[1].methods, advance, timers, api, dir, deny: () => { permission = 'denied'; } };
}

test('pending source replacement, null, corrupt input, duplicate preload and release', async t => {
  const loads = new Map();
  const { audio, video } = setup(t, (src, signal) => new Promise((res, rej) => loads.set(src.uri, { res, rej, signal })));
  const p = new video.VideoPlayer(null);
  const states = [];
  p.on('statusChange', e => states.push(e.status));
  const stale = p.replaceAsync({ uri: 'old' });
  const fresh = p.replaceAsync({ uri: '最新 RTL سلام' });
  assert.ok(loads.get('old').signal.aborted);
  p.play();
  loads.get('最新 RTL سلام').res(info); await fresh;
  assert.equal(p.playing, true);
  loads.get('old').rej(Error('404')); await stale;
  assert.equal(p.duration, 4);
  await p.replaceAsync(null); assert.equal(p.status, 'idle'); assert.equal(p.playing, false);
  const bad = p.replaceAsync({ uri: '' }); loads.get('').rej(Error('invalid')); await assert.rejects(bad);
  assert.deepEqual(states, ['loading', 'readyToPlay', 'idle', 'loading', 'error']);
  const cached = audio.preload({ uri: 'tone' }); loads.get('tone').res(info); await cached;
  assert.deepEqual(await audio.getPreloadedSources(), ['tone']);
  const a = new audio.AudioPlayer({ uri: 'tone' }); await tick(); assert.equal(a.isLoaded, true);
  await audio.clearPreloadedSource({ uri: 'tone' });
  assert.deepEqual(await audio.getPreloadedSources(), []);
  const late = p.replaceAsync({ uri: 'removed' }); p.release(); loads.get('removed').res(info); await late;
  assert.ok(loads.get('removed').signal.aborted);
  assert.equal(states.at(-1), 'loading');
});

test('aborting a streaming probe stops transport and removes the partial file', async t => {
  const dir = mkdtempSync(join(tmpdir(), 'playback-interrupted-'));
  const partials = join(dir, '.transfers', 'worker-3', 'playback');
  let started, aborts = 0;
  const firstChunk = new Promise(resolve => { started = resolve; });
  const backend = backendFactory({ cfg: { dataDir: dir, generation: 3 }, nfetch(_url, { onHead, onChunk }) {
    let fail;
    const done = new Promise((_, reject) => { fail = reject; });
    done.catch(() => {});
    onHead({ status: 200 });
    onChunk(Buffer.from('partial content'));
    started();
    return Object.assign(Promise.resolve({ done }), { abort() { aborts++; fail(new Error('aborted')); } });
  } });
  t.after(() => { backend.dispose(); rmSync(dir, { recursive: true, force: true }); });
  const controller = new AbortController();
  const probe = backend.probe({ uri: 'https://example.invalid/unfinished.mp4', useCaching: true }, controller.signal);
  await firstChunk;
  assert.equal(readdirSync(partials).length, 1);
  controller.abort();
  await assert.rejects(probe, /aborted/);
  assert.equal(aborts, 1);
  assert.deepEqual(readdirSync(partials), []);
  assert.equal(backend.cacheSize(), 0);
});

test('anchored clock, clamps, rapid changes, end and loop, background and audio session', async t => {
  const { audio, video, advance, api, timers } = setup(t);
  const v = new video.VideoPlayer('motion');
  await tick();
  v.play();
  api.scene('background');
  assert.equal(v.playing, false);
  api.scene('active');
  assert.equal(v.playing, false);
  v.staysActiveInBackground = true;
  v.play();
  api.scene('background');
  assert.equal(v.playing, true);
  api.scene('active');
  v.release();
  for (const interval of [0, -100, 50, 2 ** 40]) {
    const p = new audio.AudioPlayer('tone', interval); await tick();
    const events = [];
    p.on('playbackStatusUpdate', e => events.push(e));
    for (const [n, expected] of [[-1, 0], [NaN, 0], [Infinity, 4], [1e200, 4], [0, 0]]) {
      await p.seekTo(n, 10, 20); assert.equal(p.currentTime, expected);
    }
    p.volume = -1; assert.equal(p.volume, 0); p.volume = 7; assert.equal(p.volume, 1);
    p.muted = true; assert.ok(p.currentStatus.mute);
    for (let i = 0; i < 100; i++) { p.play(); p.pause(); }
    p.setPlaybackRate(-1); assert.equal(p.playbackRate, 0);
    p.play(); p.setPlaybackRate(3); advance(500); assert.equal(p.currentTime, 1);
    api.scene('background'); advance(500); assert.equal(p.currentTime, 1);
    api.scene('active'); p.setPlaybackRate(0.5, 'high'); advance(1000); assert.equal(p.currentTime, 1.5);
    p.loop = true; await p.seekTo(3.5); advance(1001); assert.ok(p.currentTime < 0.01);
    p.loop = false; await p.seekTo(4); advance(2); assert.equal(p.playing, false); assert.ok(events.at(-1).didJustFinish);
    await p.seekTo(0); p.play(); await audio.setIsAudioActiveAsync(false); assert.equal(p.playing, false);
    await audio.setIsAudioActiveAsync(true);
    assert.equal(p.playing, false);
    api.scene('background'); api.scene('active');
    assert.equal(p.playing, true);
    p.release();
    const count = events.length; advance(5000); assert.equal(events.length, count); assert.equal(timers.size, 0);
  }
});

test('playlist insertion, removal and loop boundaries and empty or large queues', async t => {
  const { audio } = setup(t);
  const p = new audio.AudioPlaylist([], 500, 'all');
  p.previous(); p.skipTo(-1); p.next(); p.skipTo(1); assert.equal(p.currentIndex, 0);
  p.insert('tone', 0); p.add('two'); p.skipTo(1); p.insert('zero', 0); assert.equal(p.currentIndex, 2);
  p.next(); assert.equal(p.currentIndex, 0); p.previous(); assert.equal(p.currentIndex, 2);
  p.remove(0); assert.equal(p.currentIndex, 1); p.remove(1); assert.equal(p.currentIndex, 0);
  p.clear(); for (let i = 0; i < 1000; i++) p.add(String(i));
  p.skipTo(999); p.loop = 'none'; p.next(); p.skipTo(1000); p.insert('bad', -1); p.remove(1000);
  assert.equal(p.trackCount, 1000); assert.equal(p.currentIndex, 999); await tick(); p.destroy();
});

test('microphone permissions, stream PCM payload, header while recording and protected destinations', async t => {
  const { audio, api, advance, deny } = setup(t);
  const s = new audio.AudioStream({ sampleRate: 16000, channels: 2, encoding: 'int16' });
  await assert.rejects(s.start(), /permission/); await audio.requestRecordingPermissionsAsync();
  s.stop(); await assert.rejects(s.startFileRecordingAsync()); await s.start(); await s.start();
  await assert.rejects(s.startFileRecordingAsync({ uri: 'file:///outside.wav' }), /permission/);
  let buffer; s.on('audioStreamBuffer', e => { buffer = new Int16Array(e.data); });
  const { uri } = await s.startFileRecordingAsync(); await assert.rejects(s.startFileRecordingAsync());
  advance(100); assert.ok(buffer.some(x => x !== 0));
  assert.equal(readFileSync(fileURLToPath(uri)).readUInt32LE(40), 6400);
  api.simulate({ input: 'silence' }); advance(100); assert.ok(buffer.every(x => x === 0));
  const result = await s.stopFileRecordingAsync();
  assert.equal(result.duration, 0.2); assert.equal(result.size, 12844);
  await assert.rejects(s.stopFileRecordingAsync());
  const sample = fileURLToPath(new URL('../../../examples/expo-playback/assets/sample-tone.wav', import.meta.url));
  api.simulate({ input: { path: sample } });
  await s.startFileRecordingAsync({ uri }); advance(100);
  const appended = await s.stopFileRecordingAsync();
  assert.equal(appended.duration, 0.3); assert.ok(buffer.some(x => x !== 0));
  assert.equal(readFileSync(fileURLToPath(uri)).readUInt32LE(40), 19200);
  await s.startFileRecordingAsync({ format: 'pcm' }); advance(100);
  assert.equal((await s.stopFileRecordingAsync()).size, 6400);
  s.stop(); s.release(); deny(); assert.equal((await audio.requestRecordingPermissionsAsync()).granted, false);
});

test('recorder preparation, pause/resume, delayed recording, input choice, valid WAV and AAC', async t => {
  const { audio, advance } = setup(t);
  await audio.setAudioModeAsync({ allowsRecording: true });
  const r = new audio.AudioRecorder({ sampleRate: 44100, numberOfChannels: 1, extension: '.wav', directory: 'document', fileName: 'تسجيل' });
  assert.throws(() => r.record(), /permission/); await audio.requestRecordingPermissionsAsync(); r.record();
  assert.equal(r.isRecording, false);
  assert.throws(() => r.setInput('missing')); r.setInput(r.getCurrentInput().uid);
  await r.prepareToRecordAsync(); r.record({ atTime: 0.1 }); advance(50); assert.equal(r.isRecording, false);
  advance(150); r.pause(); advance(500); r.record(); advance(100); await r.stop(); await r.stop();
  assert.match(r.uri, /Documents\/ExpoAudio/); assert.equal(readFileSync(fileURLToPath(r.uri)).readUInt32LE(40), 2 * 8820);
  if (process.platform === 'darwin') {
    await r.prepareToRecordAsync({ sampleRate: 44100, numberOfChannels: 2, extension: '.m4a', bitRate: 128000 });
    r.recordForDuration(0.5); advance(600); await r.stop();
    assert.ok(readFileSync(fileURLToPath(r.uri)).includes(Buffer.from('ftyp')));
  }
});

const hasVideoDecoder = process.platform === 'darwin' || ['ffprobe', 'ffmpeg'].every(tool =>
  spawnSync(tool, ['-version'], { stdio: 'ignore' }).status === 0);
test('backend probes and decodes real assets; HTTP headers, cache, unicode filename and errors', { skip: !hasVideoDecoder }, async t => {
  const dir = mkdtempSync(join(tmpdir(), 'playback-media-'));
  const asset = name => readFileSync(new URL('../../../examples/expo-playback/assets/' + name, import.meta.url));
  let reads = 0;
  const backend = backendFactory({ cfg: { dataDir: dir }, readUri: async (uri, headers) => {
    assert.equal(headers.Token, 'abc'); reads++; return asset('sample-motion.mp4');
  } });
  t.after(() => { backend.dispose(); rmSync(dir, { recursive: true, force: true }); });
  const src = { uri: 'https://example.invalid/asset?key=1', useCaching: true, headers: { Token: 'abc' } };
  const info = await backend.probe(src); assert.equal(info.duration, 4);
  const cached = await backend.probe(src); assert.equal(reads, 1); assert.ok(backend.cacheSize() > 0);
  backend.retire(cached); assert.equal(existsSync(cached.path), false);
  const a = await backend.frame(info, 0), b = await backend.frame(info, 2), c = await backend.frame(info, 1e90, { maxWidth: 48 });
  const duplicate = await backend.frame(info, 2); assert.equal(duplicate.path, b.path);
  assert.equal(c.width, 48); assert.ok(c.actualTime < 4); assert.ok(!readFileSync(a.path).equals(readFileSync(b.path)));
  backend.releaseFrame(a); backend.releaseFrame(b); backend.releaseFrame(duplicate); backend.releaseFrame(c);
  for (let i = 0; i < 12; i++) {
    const frame = await backend.frame(info, i / 8);
    backend.releaseFrame(frame);
  }
  assert.equal(readdirSync(dirname(info.path)).filter(file => file.endsWith('.png')).length, 2);
  assert.equal(existsSync(join(dir, 'Caches', 'Playback')), false);
  const final = backend.frame(info, 2);
  backend.retire(info);
  assert.ok(existsSync(info.path), 'an in-flight decode retains its source');
  backend.releaseFrame(await final);
  assert.equal(existsSync(info.path), false);
  backend.setCacheLimit(0); assert.equal(backend.cacheSize(), 0);
  assert.throws(() => backend.setCacheLimit(-1));
  const path = join(dir, 'نغمة 1.wav'); writeFileSync(path, asset('sample-tone.wav'));
  assert.equal((await backend.probe({ uri: pathToFileURL(path).href })).duration, 4);
  if (process.platform === 'darwin') {
    const sample = await backend.native('sample', { path, time: 1 });
    assert.ok(sample.channels[0].frames.some(x => x !== 0));
  }
  writeFileSync(path, 'bad'); await assert.rejects(backend.probe(path)); await assert.rejects(backend.probe(join(dir, 'missing')));
  await assert.rejects(backend.probe('')); await assert.rejects(backend.probe({ drm: {}, uri: path }));
});

test('view controls share a player across views, seek, present, exit, and announce routes', async () => {
  const { default: viewFactory } = await import('./playback-views.js');
  const player = { duration: 4, currentTime: 2, playing: false, play() { this.playing = true; }, pause() { this.playing = false; } };
  const events = [];
  const n = { viewName: 'ViewManagerAdapter_ExpoVideo_VideoView', props: { player: 9 } };
  const rt = { nodes: new Map([[8, n]]), parents: new Map([[8, 1]]), frames: { 8: [0, 0, 300, 150] }, window: { width: 400, height: 800 },
    ev: (...args) => events.push(args), scheduleEmit() {} };
  const controls = viewFactory(rt, new Map([[9, player]]));
  const view = { id: '8', component: n.viewName, props: { player: 9 } };
  controls.decorate(view);
  const [footer] = view.children;
  assert.equal(footer.props.position, 'absolute');
  assert.equal(footer.props.bottom, 0);
  const [toggle, rail, expand] = footer.children;
  assert.equal(toggle.children[0].props.text, 'Play');
  assert.equal(rail.children[0].props.width, '50%');
  assert.equal(expand.children[0].props.text, 'Expand');
  const touch = (lx, ly) => controls.touch(n, { phase: 'end', tag: 8, lx, ly });
  touch(20, 140); assert.ok(player.playing);
  touch(20, 60); assert.ok(player.playing);
  touch(52, 140); assert.equal(player.currentTime, 0);
  touch(144, 140); assert.equal(player.currentTime, 2);
  n.props.requiresLinearPlayback = true; touch(52, 140); assert.equal(player.currentTime, 2);
  touch(290, 140); controls.decorate(view); const root = { children: [] }; controls.finish(root);
  assert.equal(root.children[0].props.width, 400);
  await controls.prototypes.exitFullscreen.call({ nativeTag: 8 });
  assert.deepEqual(events.map(e => e[1]), ['topFullscreenEnter', 'topFullscreenExit']);
  await controls.prototypes.enterFullscreen.call({ nativeTag: 8 });
  controls.finish({ children: [] });
  assert.deepEqual(events.slice(-2).map(e => e[1]), ['topFullscreenEnter', 'topFullscreenExit']);
  n.props.nativeControls = false; assert.equal(touch(20, 140), false);
  n.viewName = 'ViewManagerAdapter_ExpoVideo_VideoAirPlayButtonView';
  const route = { id: '9', component: n.viewName, props: { tint: 0xff123456 } };
  controls.decorate(route);
  assert.equal(route.props.accessibilityLabel, 'Playback routes');
  assert.equal(route.children[0].props.color, 0xff123456);
  assert.equal(route.children[0].children[0].props.text, '↗');
  touch(20, 140);
  assert.deepEqual(events.slice(-2).map(e => e[1]), ['topBeginPresentingRoutes', 'topEndPresentingRoutes']);
});

test('zero-duration media ends once, unsupported samples and zero timeUpdate interval', async t => {
  const { audio, video, advance } = setup(t, async () => ({ ...info, duration: 0 }));
  const p = new audio.AudioPlayer('empty'); await tick();
  const statuses = []; p.on('playbackStatusUpdate', e => statuses.push(e));
  p.loop = true; p.play(); advance(1000);
  assert.equal(statuses.filter(s => s.didJustFinish).length, 1);
  const v = new video.VideoPlayer(null); await v.replaceAsync('empty');
  const updates = [], ends = [];
  v.on('timeUpdate', e => updates.push(e)); v.on('playToEnd', () => ends.push(true)); v.play(); advance(5000);
  assert.deepEqual(updates, []); assert.equal(ends.length, 1);
  assert.deepEqual(await v.generateThumbnailsAsync([]), []);
  await assert.rejects(video.clearVideoCacheAsync()); v.release(); await video.clearVideoCacheAsync();
});
