'use strict';
const fs = require('node:fs');
const path = require('node:path');
const process = require('node:process');
const crypto = require('node:crypto');
const { fileURLToPath, pathToFileURL } = require('node:url');
const { spawn, execFile } = require('node:child_process');
const { createInterface } = require('node:readline');
const exec = require('node:util').promisify(execFile);

// Keep AVFoundation and its output devices out of the renderer. This worker owns the subprocess
// and the session owns the downloaded assets and decoded frames, like the image cache.
module.exports = function backend(h, files) {
  const dir = path.join(h.cfg.dataDir, 'Caches', 'Playback');
  const cache = path.join(h.cfg.dataDir, 'Caches', 'ExpoVideo');
  const limitFile = path.join(h.cfg.dataDir, 'video-cache-size');
  let limit = fs.existsSync(limitFile) ? Number(fs.readFileSync(limitFile, 'utf8')) : 1_024_000_000;
  const cacheFiles = () => fs.existsSync(cache) ? fs.readdirSync(cache).map(name => {
    const file = path.join(cache, name); return { file, stat: fs.statSync(file) };
  }) : [];
  const cacheSize = () => cacheFiles().reduce((size, entry) => size + entry.stat.size, 0);
  function trimCache(bytes) {
    const files = cacheFiles().sort((a, b) => a.stat.mtimeMs - b.stat.mtimeMs);
    let total = files.reduce((size, entry) => size + entry.stat.size, 0);
    for (const entry of files) {
      if (total <= bytes) break;
      fs.unlinkSync(entry.file); total -= entry.stat.size;
    }
  }
  function setCacheLimit(bytes) {
    if (!Number.isSafeInteger(bytes) || bytes < 0) throw new Error('Invalid video cache size');
    limit = bytes; fs.writeFileSync(limitFile, String(bytes)); trimCache(bytes);
  }
  const mac = process.platform === 'darwin';
  const pending = new Map();
  let helper, seq = 0;
  function native(method, args) {
    if (!helper) {
      const child = spawn('swift', ['-suppress-warnings', path.join(__dirname, 'playback.swift')], { stdio: ['pipe', 'pipe', 'pipe'] });
      helper = child;
      let diagnostic = '';
      child.stderr.on('data', chunk => { diagnostic = String(chunk); });
      const fail = error => {
        if (helper !== child) return;
        helper = null;
        for (const { reject } of pending.values()) reject(error);
        pending.clear();
      };
      child.once('error', fail);
      child.stdin.on('error', fail);
      child.once('close', code => fail(new Error(diagnostic || 'AVFoundation helper exited (' + code + ')')));
      createInterface({ input: child.stdout }).on('line', line => {
        const reply = JSON.parse(line), callback = pending.get(reply.id);
        pending.delete(reply.id);
        if (callback) reply.error ? callback.reject(new Error(reply.error)) : callback.resolve(reply.result);
      });
    }
    return new Promise((resolve, reject) => {
      const id = ++seq;
      pending.set(id, { resolve, reject });
      helper.stdin.write(JSON.stringify({ id, method, ...args }) + '\n');
    });
  }

  async function probe(source) {
    if (source.drm) throw new Error('Encrypted media needs a system DRM session');
    const uri = typeof source === 'string' ? source : source.uri;
    if (!uri) throw new Error('Missing media URI');
    fs.mkdirSync(dir, { recursive: true });
    let local;
    if (uri.startsWith('file:')) local = files ? files.local(uri) : fileURLToPath(uri);
    else if (path.isAbsolute(uri)) local = files ? files.local(pathToFileURL(uri).href) : uri;
    else {
      const cacheKey = crypto.createHash('sha256').update(JSON.stringify([uri, source.headers || {}])).digest('hex');
      const cached = path.join(cache, cacheKey);
      const hit = source.useCaching && fs.existsSync(cached);
      const bytes = hit ? fs.readFileSync(cached) : await h.readUri(uri, source.headers);
      if (source.useCaching && limit >= bytes.length) {
        fs.mkdirSync(cache, { recursive: true });
        if (hit) fs.utimesSync(cached, new Date(), new Date()); else fs.writeFileSync(cached, bytes);
        trimCache(limit);
      }
      const hash = crypto.createHash('sha256').update(bytes).digest('hex');
      // Metro's /assets endpoint can carry the filename in a query parameter.
      const magic = bytes.toString('latin1', 0, 12);
      const extension = magic.startsWith('RIFF') && magic.endsWith('WAVE') ? '.wav'
        : magic.slice(4, 8) === 'ftyp' ? '.mp4' : magic.startsWith('fLaC') ? '.flac'
        : magic.startsWith('caff') ? '.caf' : magic.startsWith('FORM') ? '.aiff'
        : magic.startsWith('ID3') ? '.mp3' : (uri.match(/\.([a-z0-9]{1,8})(?:[&#?]|$)/i)?.[1] || '');

      local = path.join(dir, hash + (extension && !extension.startsWith('.') ? '.' : '') + extension);
      if (!fs.existsSync(local)) fs.writeFileSync(local, bytes);
    }
    if (mac) return { ...await native('probe', { path: local }), path: local };
    const { stdout } = await exec('ffprobe', ['-v', 'error', '-protocol_whitelist', 'file', '-show_format', '-show_streams', '-of', 'json', local]);
    const { streams, format } = JSON.parse(stdout);
    const duration = Number(format.duration);
    if (!Number.isFinite(duration)) throw new Error('Invalid media duration');
    const tracks = type => streams.filter(s => s.codec_type === type);
    const selections = type => tracks(type).map(s => ({ language: s.tags?.language, label: s.tags?.title, isDefault: !!s.disposition?.default, autoSelect: true }));
    return { path: local, duration, availableAudioTracks: selections('audio'), availableSubtitleTracks: selections('subtitle'),
      availableVideoTracks: tracks('video').map(s => { const [n, d] = s.avg_frame_rate.split('/').map(Number);
        return { id: String(s.index), size: { width: s.width, height: s.height }, frameRate: n / d || 0, isSupported: true }; }) };
  }

  const frameCache = new WeakMap();
  async function frame(info, requested, options = {}) {
    const track = info.availableVideoTracks[0];
    if (!track) throw new Error('Source has no video track');
    const time = Math.min(Math.max(0, requested), Math.max(0, info.duration - 1 / (track.frameRate || 600)));
    const maxWidth = Math.max(0, options.maxWidth || 0), maxHeight = Math.max(0, options.maxHeight || 0);
    const cache = frameCache.get(info) || new Map();
    frameCache.set(info, cache);
    const key = JSON.stringify([time, maxWidth, maxHeight]);
    if (!cache.has(key)) cache.set(key, decodeFrame(info, track, time, maxWidth, maxHeight).catch(error => { cache.delete(key); throw error; }));
    return cache.get(key);
  }
  async function decodeFrame(info, track, time, maxWidth, maxHeight) {
    const output = path.join(dir, crypto.randomUUID() + '.png');
    if (mac) return native('frame', { path: info.path, time, output, maxWidth, maxHeight });
    const fit = Math.min(1, maxWidth ? maxWidth / track.size.width : 1, maxHeight ? maxHeight / track.size.height : 1);
    const width = Math.max(1, Math.round(track.size.width * fit)), height = Math.max(1, Math.round(track.size.height * fit));
    await exec('ffmpeg', ['-v', 'error', '-protocol_whitelist', 'file', '-ss', String(time), '-i', info.path, '-frames:v', '1', '-vf', 'scale=' + width + ':' + height, output]);
    if (!fs.existsSync(output)) throw new Error('Cannot decode video frame');
    return { path: output, width, height, actualTime: time };
  }
  return { probe, frame, native, cacheSize, trimCache, setCacheLimit, sampling: mac, audible: mac && process.env.SIMCORE_AUDIO_OUT === '1', dispose() { helper?.stdin.end(); } };
};
