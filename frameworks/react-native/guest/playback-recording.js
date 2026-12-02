// Simulated microphone. Stream and recorder share the same input samples and WAV writer.
'use strict';
const fs = require('node:fs');
const path = require('node:path');
const { Buffer } = require('node:buffer');
const { pathToFileURL } = require('node:url');
const process = require('node:process');
const execFile = require('node:util').promisify(require('node:child_process').execFile);

module.exports = function recording(h, permissions, mode) {
  const { node, expo: { SharedObject } } = h;
  const devices = new Set();
  const microphone = { name: 'OneSim microphone', type: 'MicrophoneBuiltIn', uid: 'onesim-input' };
  const now = () => node.performance.now();
  const check = () => { if (!permissions.get().granted) throw new Error('Microphone permission is required'); };
  function destination(options, extension) {
    const name = options.fileName || 'recording-' + node.randomUUID();
    if (/[\\/]|\.\./.test(name) || !/^\.[a-z0-9]+$/i.test(extension)) throw new Error('Invalid recording filename');
    const uri = options.uri || pathToFileURL(path.join(h.cfg.dataDir, options.directory === 'document' ? 'Documents' : 'Caches', 'ExpoAudio', name + extension)).href;
    const file = permissions.files.local(uri, true);
    if (path.extname(file).toLowerCase() !== extension) throw new Error('Recording format does not match the file extension');
    fs.mkdirSync(path.dirname(file), { recursive: true });
    return file;
  }
  // A host-supplied WAV loops at its own sample rate; the stream and recorder can request different formats.
  let inputSample = (frame, rate) => Math.sin(2 * Math.PI * 440 * frame / rate) * 0.25;
  function simulate(input) {
    if (input === 'silence') { inputSample = () => 0; return; }
    if (input === 'tone') { inputSample = (frame, rate) => Math.sin(2 * Math.PI * 440 * frame / rate) * 0.25; return; }
    if (!input?.path) throw new Error('Expected tone, silence or a PCM WAV path');
    const data = fs.readFileSync(input.path);
    if (data.toString('ascii', 0, 4) !== 'RIFF' || data.toString('ascii', 8, 12) !== 'WAVE') throw new Error('Expected a PCM WAV file');
    let format, pcm;
    for (let offset = 12; offset + 8 <= data.length;) {
      const id = data.toString('ascii', offset, offset + 4), size = data.readUInt32LE(offset + 4);
      const start = offset + 8;
      if (start + size > data.length) throw new Error('Truncated WAV chunk');
      if (id === 'fmt ' && size >= 16) format = data.subarray(start, start + size);
      if (id === 'data') pcm = data.subarray(start, start + size);
      offset = start + size + (size % 2);
    }
    if (!format || !pcm) throw new Error('Missing WAV format or data');
    const code = format.readUInt16LE(0), channels = format.readUInt16LE(2), rate = format.readUInt32LE(4);
    const bytes = format.readUInt16LE(14) / 8, align = format.readUInt16LE(12);
    if (!channels || !rate || align !== channels * bytes ||
      !(code === 1 && [1, 2, 3, 4].includes(bytes) || code === 3 && bytes === 4)) throw new Error('Unsupported WAV input format');
    const frames = Math.floor(pcm.length / align);
    inputSample = (frame, outRate, channel) => {
      if (!frames) return 0;
      const offset = (Math.floor(frame * rate / outRate) % frames) * align + (channel % channels) * bytes;
      if (code === 3) return Math.max(-1, Math.min(1, pcm.readFloatLE(offset) || 0));
      return bytes === 1 ? (pcm[offset] - 128) / 128 : pcm.readIntLE(offset, bytes) / 2 ** (8 * bytes - 1);
    };
  }
  function wav(format, size) {
    const header = Buffer.alloc(44);
    const { sampleRate, channels, encoding } = format, bytes = encoding === 'float32' ? 4 : 2;
    header.write('RIFF'); header.writeUInt32LE(36 + size, 4); header.write('WAVEfmt ', 8);
    header.writeUInt32LE(16, 16); header.writeUInt16LE(bytes === 4 ? 3 : 1, 20); header.writeUInt16LE(channels, 22);
    header.writeUInt32LE(sampleRate, 24); header.writeUInt32LE(sampleRate * channels * bytes, 28);
    header.writeUInt16LE(channels * bytes, 32); header.writeUInt16LE(bytes * 8, 34);
    header.write('data', 36); header.writeUInt32LE(size, 40);
    return header;
  }
  class Capture extends SharedObject {
    constructor(options = {}) {
      super();
      this.id = node.randomUUID();
      this.configure(options);
      this.frames = 0;
      devices.add(this);
    }
    configure(opts) {
      this.sampleRate = opts.sampleRate ?? 48000;
      this.channels = opts.channels ?? opts.numberOfChannels ?? 1;
      this.encoding = opts.encoding ?? 'float32';
      const blockAlign = this.channels * (this.encoding === 'float32' ? 4 : 2);
      if (!Number.isInteger(this.channels) || this.channels < 1 || blockAlign > 65535 ||
          !Number.isInteger(this.sampleRate) || this.sampleRate < 1 || this.sampleRate * blockAlign > 0xffffffff ||
          !['int16', 'float32'].includes(this.encoding)) throw new Error('Invalid PCM format');
    }
    begin() {
      check();
      if (this.running) return;
      this.running = true;
      this.started = now();
      this.startFrames = this.frames;
      this.timer = node.setInterval(() => this.flush(), 20);
    }
    flush() {
      if (!this.running) return;
      const target = this.startFrames + Math.floor((now() - this.started) * this.sampleRate / 1000);
      while (this.frames < target) {
        const count = Math.min(Math.max(1, Math.floor(8192 / this.channels)), target - this.frames);
        const data = this.encoding === 'float32' ? new Float32Array(count * this.channels) : new Int16Array(count * this.channels);
        for (let i = 0; i < count; i++) {
          for (let c = 0; c < this.channels; c++) {
            const sample = inputSample(this.frames + i, this.sampleRate, c);
            data[i * this.channels + c] = this.encoding === 'float32' ? sample : Math.round(sample * 32767);
          }
        }
        if (this.options?.isMeteringEnabled) {
          let sum = 0;
          for (let i = 0; i < data.length; i += this.channels) sum += (data[i] / 32768) ** 2;
          this.metering = Math.max(-160, 10 * Math.log10(sum / count));
        }
        this.frames += count;
        if (this.fd !== undefined) {
          fs.writeSync(this.fd, Buffer.from(data.buffer), 0, data.byteLength, this.headerSize + this.fileOffset + this.size);
          this.size += data.byteLength;
          if (this.headerSize && this.size <= 0xffffffff - 36) fs.writeSync(this.fd, wav(this, this.size), 0, 44, 0);
        }
        if (this.isStreaming) this.emit('audioStreamBuffer', { data: data.buffer, channels: this.channels, sampleRate: this.sampleRate, timestamp: (this.frames - count) / this.sampleRate });
      }
    }
    halt() { this.flush(); this.running = false; node.clearInterval(this.timer); }
    fileStart(file, raw = false, append = false) {
      this.size = 0; this.fileOffset = 0; this.headerSize = raw ? 0 : 44;
      const existing = append && fs.existsSync(file);
      this.fd = fs.openSync(file, existing ? 'r+' : 'w');
      if (existing) {
        const length = fs.fstatSync(this.fd).size;
        if (raw) this.fileOffset = length;
        else if (length) {
          const header = Buffer.alloc(44);
          fs.readSync(this.fd, header, 0, 44, 0);
          this.size = length - 44;
          if (this.size < 0 || this.size > 0xffffffff - 36 || !header.equals(wav(this, this.size))) {
            this.fileEnd();
            throw new Error('Existing WAV has a different PCM format or an invalid header');
          }
        }
      }
      if (!raw && !this.size) fs.writeSync(this.fd, wav(this, 0), 0, 44, 0);
    }
    fileEnd() { if (this.fd !== undefined) { fs.closeSync(this.fd); this.fd = undefined; } }
    release() { this.halt(); this.fileEnd(); node.clearTimeout(this.alarm); devices.delete(this); super.release(); }
  }
  class AudioStream extends Capture {
    get isStreaming() { return !!this.running; }
    async start() { if (this.running) return; this.frames = 0; this.begin(); this.emit('audioStreamStatus', { isStreaming: true }); }
    stop() { this.halt(); this.fileEnd(); this.emit('audioStreamStatus', { isStreaming: false }); }
    async startFileRecordingAsync(options = {}) {
      if (!this.running || this.fd !== undefined) throw new Error('Stream must be running without an active file recording');
      const format = options.format ?? 'wav';
      if (!['wav', 'pcm'].includes(format)) throw new Error('Invalid stream format');
      this.flush();
      this.file = destination(options, '.' + format);
      this.fileStart(this.file, format === 'pcm', true);
      return { uri: pathToFileURL(this.file).href };
    }
    async stopFileRecordingAsync() {
      if (this.fd === undefined) throw new Error('No file recording');
      this.flush(); this.fileEnd();
      return { uri: pathToFileURL(this.file).href, duration: this.size / (this.channels * (this.encoding === 'float32' ? 4 : 2) * this.sampleRate),
        size: this.size + this.headerSize, sampleRate: this.sampleRate, channels: this.channels, encoding: this.encoding };
    }
  }
  class AudioRecorder extends Capture {
    constructor(options) { super(options); this.options = options || {}; this.prepared = false; }
    get currentTime() { return this.frames * 1000 / this.sampleRate; }
    get uri() { return this.file ? pathToFileURL(this.file).href : null; }
    get isRecording() { return !!this.running; }
    async prepareToRecordAsync(options = this.options) {
      check();
      if (this.finalizing) await this.finalizing;
      this.options = options;
      this.pause(); this.fileEnd();
      this.configure({ ...options, encoding: 'int16' });
      const ext = options.extension || '.m4a';
      if (!['.wav', '.caf', '.m4a', '.aif', '.aiff'].includes(ext)) throw new Error('Unsupported recording extension ' + ext);
      this.file = destination(options, ext);
      const direct = ext === '.wav' && (!options.outputFormat || options.outputFormat === 'lpcm') &&
        !options.linearPCMIsFloat && !options.linearPCMIsBigEndian && (options.linearPCMBitDepth ?? 16) === 16;
      this.pcm = direct ? this.file : destination({ directory: options.directory }, '.wav');
      this.fileStart(this.pcm);
      this.limit = null; this.frames = 0; this.prepared = true;
    }
    record(options = {}) {
      check();
      if (!mode.allowsRecording) throw new Error('Recording is disabled by audio mode');
      if (!this.prepared || this.running) return this.getStatus();
      node.clearTimeout(this.alarm);
      const start = () => {
        this.begin();
        if (options.forDuration != null) this.limit = options.forDuration;
        if (this.limit != null) this.scheduleAt(now() + Math.max(0, this.limit * 1000 - this.currentTime), () => this.stop().catch(e => h.log(e.message)));
      };
      if (options.atTime > 0) this.scheduleAt(now() + options.atTime * 1000, start); else start();
      return this.getStatus();
    }
    scheduleAt(deadline, fn) {
      const remaining = deadline - now();
      this.alarm = node.setTimeout(remaining > 2147483647 ? () => this.scheduleAt(deadline, fn) : fn, Math.min(2147483647, Math.max(0, remaining)));
    }
    pause() { node.clearTimeout(this.alarm); this.halt(); }
    startRecordingAtTime(seconds) { this.record({ atTime: Math.max(0, seconds - now() / 1000) }); }
    recordForDuration(seconds) { this.record({ forDuration: seconds }); }
    async stop() {
      check(); this.pause();
      if (!this.prepared) return this.finalizing;
      this.fileEnd(); this.prepared = false;
      if (this.file !== this.pcm) {
        const ext = path.extname(this.file);
        const format = { '.m4a': 'm4af', '.caf': 'caff', '.aif': 'AIFF', '.aiff': 'AIFF', '.wav': 'WAVE' }[ext];
        const settings = this.options;
        let codec = settings.outputFormat || (ext === '.m4a' ? 'aac' : 'lpcm');
        const args = [];
        if (codec === 'lpcm') {
          const endian = (settings.linearPCMIsBigEndian ?? ext.startsWith('.aif')) ? 'BE' : 'LE';
          codec = endian + (settings.linearPCMIsFloat ? 'F' : 'I') + (settings.linearPCMBitDepth || 16);
        } else {
          if (settings.bitRate) args.push('-b', String(settings.bitRate));
          if (settings.audioQuality != null) args.push('-q', String(settings.audioQuality));
          const strategy = ['constant', 'longTermAverage', 'variableConstrained', 'variable'].indexOf(settings.bitRateStrategy);
          if (strategy >= 0) args.push('-s', String(strategy));
        }
        const output = destination({ directory: settings.directory }, ext);
        const encode = process.platform === 'darwin'
          ? execFile('afconvert', ['-f', format, '-d', String(codec).trim(), ...args, this.pcm, output])
          : execFile('ffmpeg', ['-y', '-loglevel', 'error', '-i', this.pcm, ...(ext === '.m4a' && settings.bitRate ? ['-b:a', String(settings.bitRate)] : []), output]);
        this.finalizing = encode.then(() => fs.renameSync(output, this.file)).finally(() => {
          fs.rmSync(this.pcm, { force: true }); fs.rmSync(output, { force: true }); this.finalizing = null;
        });
        await this.finalizing;
      }
      this.emit('recordingStatusUpdate', { id: this.id, isFinished: true, hasError: false, error: null, url: this.uri });
    }
    getStatus() {
      return { canRecord: this.prepared, isRecording: this.isRecording, durationMillis: this.prepared ? Math.round(this.currentTime) : 0,
        fileSize: this.file && fs.existsSync(this.file) ? fs.statSync(this.file).size : 0, mediaServicesDidReset: false, url: this.uri,
        ...(this.options.isMeteringEnabled ? { metering: this.metering ?? -160 } : {}) };
    }
    getAvailableInputs() { return [microphone]; }
    getCurrentInput() { return microphone; }
    setInput(uid) { if (uid !== microphone.uid) throw new Error('Unknown input ' + uid); }
  }
  return { AudioRecorder, AudioStream, simulate, scene(state) {
    for (const d of devices) if (d instanceof AudioRecorder && !mode.allowsBackgroundRecording) {
      if (state === 'background' && d.running) { d.pause(); d.resumeOnForeground = true; }
      if (state === 'active' && d.resumeOnForeground) { d.resumeOnForeground = false; d.record(); }
    }
  }, dispose() { for (const d of devices) d.release(); } };
};
