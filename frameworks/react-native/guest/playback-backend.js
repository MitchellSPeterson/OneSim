'use strict';
const fs = require('node:fs');
const path = require('node:path');
const process = require('node:process');
const crypto = require('node:crypto');
const { Buffer } = require('node:buffer');
const { fileURLToPath, pathToFileURL } = require('node:url');
const { spawn, execFile } = require('node:child_process');
const { createInterface } = require('node:readline');
const exec = require('node:util').promisify(execFile);

// Keep AVFoundation and its output devices out of the renderer. The supervisor removes this
// private transfer directory when the worker exits, including on reload.
module.exports = function backend(h, files) {
  const dir = path.join(h.cfg.dataDir, '.transfers', 'worker-' + (h.cfg.generation ?? 0), 'playback');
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
  let helper, seq = 0, disposed = false;
  function native(method, args) {
    if (disposed) return Promise.reject(new Error('Playback worker closed'));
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
        let reply;
        try { reply = JSON.parse(line); }
        catch {
          fail(new Error('Invalid reply from AVFoundation helper'));
          child.kill();
          return;
        }
        const callback = pending.get(reply?.id);
        if (!callback) return;
        pending.delete(reply.id);
        reply.error ? callback.reject(new Error(reply.error)) : callback.resolve(reply.result);
      });
    }
    return new Promise((resolve, reject) => {
      const id = ++seq;
      pending.set(id, { resolve, reject });
      helper.stdin.write(JSON.stringify({ id, method, ...args }) + '\n');
    });
  }

  const remoteSources = new WeakMap();
  function retire(info) {
    const source = remoteSources.get(info);
    if (!source) return;
    source.retired = true;
    if (!source.readers) fs.rmSync(info.path, { force: true });
  }
  async function useSource(info, work) {
    const source = remoteSources.get(info);
    if (!source) return work();
    if (source.retired) throw new Error('Playback source released');
    source.readers++;
    try { return await work(); }
    finally {
      source.readers--;
      if (source.retired && !source.readers) fs.rmSync(info.path, { force: true });
    }
  }

  async function download(uri, headers, output, signal) {
    signal?.throwIfAborted();
    if (!h.nfetch || !/^https?:/i.test(uri)) {
      const bytes = await h.readUri(uri, headers);
      signal?.throwIfAborted();
      if (disposed) throw new Error('Playback worker closed');
      fs.writeFileSync(output, bytes);
      return;
    }
    const fd = fs.openSync(output, 'wx');
    let request;
    const abort = () => request.abort();
    try {
      request = h.nfetch(uri, { headers,
        onHead(res) {
          if (res.status < 200 || res.status >= 300) throw new Error(`HTTP ${res.status} for ${uri}`);
        },
        onChunk(bytes) {
          if (disposed) throw new Error('Playback worker closed');
          for (let offset = 0; offset < bytes.length;) offset += fs.writeSync(fd, bytes, offset, bytes.length - offset);
        },
      });
      signal?.addEventListener('abort', abort, { once: true });
      const response = await request;
      await response.done;
    } finally {
      signal?.removeEventListener('abort', abort);
      fs.closeSync(fd);
    }
  }

  async function probe(source, signal) {
    signal?.throwIfAborted();
    if (disposed) throw new Error('Playback worker closed');
    if (source.drm) throw new Error('Encrypted media needs a system DRM session');
    const uri = typeof source === 'string' ? source : source.uri;
    if (!uri) throw new Error('Missing media URI');
    if (uri.startsWith('file:')) return inspect(files ? files.local(uri) : fileURLToPath(uri));
    if (path.isAbsolute(uri)) return inspect(files ? files.local(pathToFileURL(uri).href) : uri);
    fs.mkdirSync(dir, { recursive: true });
    const incoming = path.join(dir, crypto.randomUUID());
    const cacheKey = crypto.createHash('sha256').update(JSON.stringify([uri, source.headers || {}])).digest('hex');
    const cached = path.join(cache, cacheKey);
    let local = incoming, ready = false;
    try {
      const hit = source.useCaching && fs.existsSync(cached);
      if (hit) {
        fs.copyFileSync(cached, incoming, fs.constants.COPYFILE_FICLONE);
        fs.utimesSync(cached, new Date(), new Date());
      } else await download(uri, source.headers, incoming, signal);
      signal?.throwIfAborted();
      if (disposed) throw new Error('Playback worker closed');
      // Metro's /assets endpoint can carry the filename in a query parameter.
      const signature = Buffer.alloc(12);
      const fd = fs.openSync(incoming, 'r');
      try { fs.readSync(fd, signature); }
      finally { fs.closeSync(fd); }
      const magic = signature.toString('latin1');
      const extension = magic.startsWith('RIFF') && magic.endsWith('WAVE') ? '.wav'
        : magic.slice(4, 8) === 'ftyp' ? '.mp4' : magic.startsWith('fLaC') ? '.flac'
        : magic.startsWith('caff') ? '.caf' : magic.startsWith('FORM') ? '.aiff'
        : magic.startsWith('ID3') ? '.mp3' : (uri.match(/\.([a-z0-9]{1,8})(?:[&#?]|$)/i)?.[1] || '');

      local = incoming + (extension && !extension.startsWith('.') ? '.' : '') + extension;
      if (local !== incoming) fs.renameSync(incoming, local);
      const info = await inspect(local);
      signal?.throwIfAborted();
      if (disposed) throw new Error('Playback worker closed');
      if (!hit && source.useCaching && limit >= fs.statSync(local).size) {
        fs.mkdirSync(cache, { recursive: true });
        fs.copyFileSync(local, cached, fs.constants.COPYFILE_FICLONE);
        trimCache(limit);
      }
      remoteSources.set(info, { readers: 0, retired: false });
      ready = true;
      return info;
    } finally {
      if (!ready) {
        fs.rmSync(incoming, { force: true });
        if (local !== incoming) fs.rmSync(local, { force: true });
      }
    }
  }

  async function inspect(local) {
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

  const frameCache = new WeakMap(), frameEntries = new WeakMap(), unusedFrames = new Set();
  async function frame(info, requested, options = {}) {
    const track = info.availableVideoTracks[0];
    if (!track) throw new Error('Source has no video track');
    const time = Math.min(Math.max(0, requested), Math.max(0, info.duration - 1 / (track.frameRate || 600)));
    const maxWidth = Math.max(0, options.maxWidth || 0), maxHeight = Math.max(0, options.maxHeight || 0);
    const cache = frameCache.get(info) || new Map();
    frameCache.set(info, cache);
    const key = JSON.stringify([time, maxWidth, maxHeight]);
    let entry = cache.get(key);
    if (!entry) {
      entry = { refs: 0, cache, key };
      entry.promise = useSource(info, () => decodeFrame(info, track, time, maxWidth, maxHeight)).then(result => {
        entry.path = result.path;
        frameEntries.set(result, entry);
        return result;
      }, error => { cache.delete(key); throw error; });
      cache.set(key, entry);
    }
    entry.refs++;
    unusedFrames.delete(entry);
    return entry.promise;
  }
  function releaseFrame(frame) {
    const entry = frameEntries.get(frame);
    if (!entry || entry.refs === 0 || --entry.refs !== 0) return;
    unusedFrames.add(entry);
    // Keep the most recent inactive images available while the host renders a queued tree.
    // Live views and thumbnails retain their own frames, with no cap on what callers can request.
    if (unusedFrames.size > 2) {
      const oldest = unusedFrames.values().next().value;
      unusedFrames.delete(oldest);
      oldest.cache.delete(oldest.key);
      fs.rmSync(oldest.path, { force: true });
    }
  }
  async function decodeFrame(info, track, time, maxWidth, maxHeight) {
    if (disposed) throw new Error('Playback worker closed');
    fs.mkdirSync(dir, { recursive: true });
    const output = path.join(dir, crypto.randomUUID() + '.png');
    try {
      if (mac) return await native('frame', { path: info.path, time, output, maxWidth, maxHeight });
      const fit = Math.min(1, maxWidth ? maxWidth / track.size.width : 1, maxHeight ? maxHeight / track.size.height : 1);
      const width = Math.max(1, Math.round(track.size.width * fit)), height = Math.max(1, Math.round(track.size.height * fit));
      await exec('ffmpeg', ['-v', 'error', '-protocol_whitelist', 'file', '-ss', String(time), '-i', info.path, '-frames:v', '1', '-vf', 'scale=' + width + ':' + height, output]);
      if (!fs.existsSync(output)) throw new Error('Cannot decode video frame');
      return { path: output, width, height, actualTime: time };
    } catch (error) {
      fs.rmSync(output, { force: true });
      throw error;
    }
  }
  return { probe, frame, releaseFrame, retire, native, useSource, cacheSize, trimCache, setCacheLimit,
    sampling: mac, audible: mac && process.env.SIMCORE_AUDIO_OUT === '1',
    dispose() {
      disposed = true;
      helper?.stdin.end();
      fs.rmSync(dir, { recursive: true, force: true });
    },
  };
};
