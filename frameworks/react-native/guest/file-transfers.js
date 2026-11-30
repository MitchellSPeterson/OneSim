'use strict';
const fs = require('node:fs');
const path = require('node:path');
const crypto = require('node:crypto');
const { Buffer, isUtf8 } = require('node:buffer');
const { URL, pathToFileURL } = require('node:url');

const downloadEvent = 'expo-file-system.downloadProgress';
const uploadEvent = 'expo-file-system.uploadProgress';

function suggestedFilename(response) {
  const disposition = response.get('content-disposition') ?? '';
  const names = [...disposition.matchAll(/;\s*(filename\*?)\s*=\s*(?:"((?:[^"\\]|\\.)*)"|([^;]*))/gi)];
  const ordinary = names.find(([, field]) => field.toLowerCase() === 'filename');
  const extended = names.find(([, field]) => field.toLowerCase() === 'filename*');
  const encoded = (extended?.[2] ?? extended?.[3])?.match(/^utf-8'[^']*'(.*)$/i);
  const decode = (value) => {
    try { return decodeURIComponent(value); } catch (_) { return value; }
  };
  const fromURL = new URL(response.url).pathname.split('/').pop();
  const name = (encoded ? decode(encoded[1]) : ordinary?.[2]?.replace(/\\(.)/g, '$1') ?? ordinary?.[3]?.trim()) || decode(fromURL);
  const leaf = path.posix.basename(name.replace(/\\/g, '/')).replace(/[\x00-\x1f\x7f]/g, '');
  return leaf && leaf !== '.' && leaf !== '..' ? leaf : 'download';
}

function contentLength(response) {
  if (response.get('content-encoding') && response.get('content-encoding') !== 'identity') return -1;
  const length = response.get('content-length');
  return length != null && /^\d+$/.test(length) && Number.isSafeInteger(Number(length)) ? Number(length) : -1;
}

function setHeader(headers, key, value) {
  for (const name of Object.keys(headers)) if (name.toLowerCase() === key) delete headers[name];
  headers[key] = value;
}

function getHeader(headers, key) {
  return Object.entries(headers).find(([name]) => name.toLowerCase() === key)?.[1];
}

function multipart(file, options, headers, mimeType) {
  const boundary = crypto.randomUUID();
  const filename = path.basename(file);
  const quoted = (value) => String(value).replace(/["\r\n]/g, (c) => '%' + c.charCodeAt(0).toString(16).toUpperCase().padStart(2, '0'));
  const type = options.mimeType ?? mimeType ?? 'application/octet-stream';
  if (/\r|\n/.test(type)) throw new Error('Invalid multipart MIME type');
  const fields = Object.entries(options.parameters ?? {}).map(([key, value]) =>
    `--${boundary}\r\nContent-Disposition: form-data; name="${quoted(key)}"\r\n\r\n${value}\r\n`);
  fields.push(`--${boundary}\r\nContent-Disposition: form-data; name="${quoted(options.fieldName ?? filename)}"; filename="${quoted(filename)}"\r\nContent-Type: ${type}\r\n\r\n`);
  setHeader(headers, 'content-type', `multipart/form-data; boundary=${boundary}`);
  return { file, prefix: fields.join(''), suffix: `\r\n--${boundary}--\r\n` };
}

module.exports = function createTransfers({ cfg, nfetch, expo: { SharedObject } }, local, emitOn, fileType) {
  const legacyDownloads = new Map();
  const legacyUploads = new Map();
  const modernDownloads = new Map();
  const downloadPath = path.join(cfg.dataDir, '.transfers');
  const staging = path.join(downloadPath, 'worker-' + (cfg.generation ?? 0));
  const checkpointPath = (id) => path.join(downloadPath, id + '.resume');

  function freshTask(register, uuid, transfer) {
    if (uuid != null && register.has(uuid)) throw new Error('File transfer with this ID is already active');
    const task = {};
    if (uuid != null) register.set(uuid, task);
    task.result = transfer(task).finally(() => { if (uuid != null) register.delete(uuid); });
    return task;
  }

  function stop(task, intent) {
    if (!task || task.intent === 'cancel') return;
    task.intent = intent;
    task.abort?.();
  }

  async function pause(task) {
    if (!task) throw new Error('Download task is not active');
    stop(task, 'pause');
    await task.result;
    return { resumeData: task.resumeData ?? null };
  }

  function parseCheckpoint(token, source, destination, directory) {
    let saved;
    try {
      saved = JSON.parse(Buffer.from(token, 'base64').toString('utf8'));
      if (!/^[a-f0-9-]{36}$/.test(saved.id) || saved.source !== source ||
          saved.destination !== destination || saved.directory !== directory ||
          (saved.validator != null && typeof saved.validator !== 'string')) throw new Error();
      if (!fs.statSync(checkpointPath(saved.id)).isFile()) throw new Error();
    } catch (_) {
      throw new Error('Invalid or expired download resume data');
    }
    return saved;
  }

  async function download(task, source, uri, directory, options, progress, mode, resumeData) {
    options ??= {};
    const legacy = mode === 'legacy';
    const downloadTask = mode === 'task';
    const overwrite = legacy || downloadTask || options.idempotent;
    source = new URL(source).href;
    const destination = local(uri, true);
    const targetDirectory = directory ? destination : path.dirname(destination);
    if (!downloadTask && !fs.statSync(targetDirectory, { throwIfNoEntry: false })?.isDirectory()) {
      throw new Error('Download destination directory does not exist');
    }
    if (!directory && !overwrite && fs.existsSync(destination)) throw new Error('Download destination already exists');
    if (legacy && source.startsWith('file:')) {
      const from = local(source);
      if (from !== destination) fs.copyFileSync(from, destination);
      return null;
    }
    if (!/^https?:/.test(source)) throw new Error('Download URL must use HTTP or HTTPS');

    fs.mkdirSync(staging, { recursive: true, mode: 0o700 });
    const id = crypto.randomUUID();
    const temp = path.join(staging, id);
    const saved = resumeData == null ? null : parseCheckpoint(resumeData, source, destination, directory);
    const checkpoint = saved && checkpointPath(saved.id);
    const headers = { ...options.headers };
    if (!getHeader(headers, 'accept-encoding')) headers['accept-encoding'] = 'identity';
    const customRange = getHeader(headers, 'range') != null;
    let offset = saved?.validator && !customRange ? fs.statSync(checkpoint).size : 0;
    let validator = saved?.validator ?? null;
    let fd;
    let received = 0;
    let reported = -1;
    let lastUpdate = 0;
    let total = -1;
    let finalPath = destination;
    let expectedRangeBytes;
    let hash = options.md5 ? crypto.createHash('md5') : null;
    const restart = new Error('HTTP range was rejected');
    const report = (final = false) => {
      if (!progress) return;
      const now = Date.now();
      const bytesWritten = offset + received;
      if (bytesWritten === reported || (!final && now - lastUpdate < 100 && bytesWritten !== total)) return;
      lastUpdate = now;
      reported = bytesWritten;
      progress({ bytesWritten, totalBytes: total });
    };
    const record = (chunk) => {
      let written = 0;
      while (written < chunk.length) {
        const count = fs.writeSync(fd, chunk, written, chunk.length - written);
        if (!count) throw new Error('Unable to write downloaded bytes');
        written += count;
      }
      hash?.update(chunk);
      received += chunk.length;
      report();
    };

    try {
      if (offset) {
        headers.range = `bytes=${offset}-`;
        setHeader(headers, 'if-range', validator);
        fs.copyFileSync(checkpoint, temp, fs.constants.COPYFILE_FICLONE);
      }
      fd = fs.openSync(temp, offset ? 'a' : 'wx', 0o600);
      const fetchDownload = async (requestHeaders) => {
        const request = nfetch(source, {
          headers: requestHeaders,
          onHead(response) {
            if (offset && response.status === 416) throw restart;
            if (offset && response.status !== 206) {
              offset = 0;
              fs.ftruncateSync(fd, 0);
            }
            if (!legacy && (response.status < 200 || response.status >= 300)) throw new Error(`Download failed with HTTP status ${response.status}`);
            total = contentLength(response);
            if (offset) {
              const range = response.get('content-range')?.match(/^bytes (\d+)-(\d+)\/(\d+|\*)$/);
              if (!range || Number(range[1]) !== offset || Number(range[2]) < offset ||
                  (response.get('content-encoding') && response.get('content-encoding') !== 'identity')) {
                throw restart;
              }
              expectedRangeBytes = Number(range[2]) - offset + 1;
              total = range[3] === '*' ? -1 : Number(range[3]);
              if (hash) {
                const input = fs.openSync(checkpoint, 'r');
                try {
                  const buffer = Buffer.alloc(64 * 1024);
                  for (let length; (length = fs.readSync(input, buffer, 0, buffer.length, null)) > 0;) hash.update(buffer.subarray(0, length));
                } finally {
                  fs.closeSync(input);
                }
              }
            }
            const etag = response.get('etag');
            validator = customRange ? null : (etag && !etag.startsWith('W/') ? etag : response.get('last-modified'));
            if (contentLength(response) === -1 && response.get('content-encoding')) validator = null;
            if (directory) finalPath = local(pathToFileURL(path.join(targetDirectory, suggestedFilename(response))), true);
          },
          onChunk: record,
        });
        task.abort = request.abort;
        const response = await request;
        await response.done;
        return response;
      };
      let response;
      try {
        try { response = await fetchDownload(headers); }
        catch (error) {
          if (error !== restart || task.intent) throw error;
          delete headers.range;
          delete headers['if-range'];
          const originalIfRange = getHeader(options.headers ?? {}, 'if-range');
          if (originalIfRange != null) headers['if-range'] = originalIfRange;
          offset = 0;
          fs.ftruncateSync(fd, 0);
          response = await fetchDownload(headers);
        }
        if (!task.intent) report(true);
      } catch (error) {
        if (task.intent !== 'pause' && task.intent !== 'cancel') throw error;
      }
      if (task.intent === 'cancel') {
        if (legacy) return null;
        throw new Error('Download cancelled');
      }
      fs.closeSync(fd);
      fd = undefined;
      if (task.intent === 'pause') {
        task.resumeData = Buffer.from(JSON.stringify({ id, source, destination, directory, validator })).toString('base64');
        fs.renameSync(temp, checkpointPath(id));
        if (checkpoint) fs.rmSync(checkpoint, { force: true });
        return null;
      }
      if (expectedRangeBytes != null && (received !== expectedRangeBytes || (total >= 0 && offset + received !== total))) {
        throw new Error('Incomplete HTTP range response while resuming download');
      }
      finalPath = local(pathToFileURL(finalPath), true);
      if (downloadTask) fs.mkdirSync(path.dirname(finalPath), { recursive: true });
      if (overwrite) fs.renameSync(temp, finalPath);
      else fs.linkSync(temp, finalPath); // atomic no-clobber promotion, even for simultaneous downloads
      if (checkpoint) fs.rmSync(checkpoint, { force: true });
      const uri = pathToFileURL(finalPath).href;
      if (!legacy) return uri;
      const md5 = hash?.digest('hex');
      return { uri, ...responseInfo(response, true), ...(md5 != null && { md5 }) };
    } finally {
      if (fd !== undefined) fs.closeSync(fd);
      fs.rmSync(temp, { force: true });
    }
  }

  function responseInfo(response, legacy) {
    const result = { status: response.status, headers: Object.fromEntries(response.headers) };
    if (legacy) result.mimeType = response.get('content-type')?.split(';', 1)[0].trim().toLowerCase() || null;
    return result;
  }

  async function upload(task, target, uri, options, progress, legacy) {
    const url = new URL(target).href;
    if (!/^https?:/.test(url)) throw new Error('Upload URL must use HTTP or HTTPS');
    const file = local(uri);
    if (!fs.statSync(file).isFile()) throw new Error('Upload source is not a file');
    const method = String(options.httpMethod ?? 'POST').toUpperCase();
    const headers = { ...options.headers };
    const upload = options.uploadType === 1 ? multipart(file, options, headers, fileType(uri)) : { file };
    const request = nfetch(url, {
      method, headers, upload,
      onUploadProgress: progress ? (bytesSent, totalBytes) => progress({ bytesSent, totalBytes }) : undefined,
    });
    task.abort = request.abort;
    try {
      const response = await request;
      const bytes = await response.done;
      if (task.intent === 'cancel') throw new Error('Upload cancelled');
      const body = isUtf8(bytes) ? bytes.toString('utf8') : legacy ? null : '';
      return { ...responseInfo(response, legacy), body };
    } catch (error) {
      if (legacy && task.intent === 'cancel') return null;
      throw error;
    }
  }

  class FileSystemDownloadTask extends SharedObject {
    #active;
    #completed = false;
    #start(url, to, options, resumeData) {
      if (this.#active) throw new Error('Download is already active');
      this.#completed = false;
      const task = freshTask(null, null, (task) => download(task, url, to.uri, to._d, options,
        (progress) => this.emit('progress', progress), 'task', resumeData));
      this.#active = task;
      return task.result.then((result) => {
        this.#completed = result != null;
        return result;
      }).finally(() => { this.#active = undefined; });
    }
    async start(url, to, options = {}) { return this.#start(url, to, options); }
    async resume(url, to, data, options = {}) { return this.#start(url, to, options, data); }
    async pause() { return pause(this.#active); }
    async acknowledgeBackgroundCompletionAsync() {
      if (!this.#completed) throw new Error('Background completion can only be acknowledged after a successful download');
    }
    cancel() { stop(this.#active, 'cancel'); }
    release() { this.cancel(); super.release(); }
  }

  class FileSystemUploadTask extends SharedObject {
    #active;
    async start(url, file, options = {}) {
      if (this.#active) throw new Error('Upload is already active');
      const task = freshTask(null, null, (task) => upload(task, url, file.uri, options,
        (progress) => this.emit('progress', progress), false));
      this.#active = task;
      try { return await task.result; }
      finally { this.#active = undefined; }
    }
    cancel() { stop(this.#active, 'cancel'); }
    release() { this.cancel(); super.release(); }
  }

  return {
    methods: {
      FileSystemDownloadTask, FileSystemUploadTask,
      async downloadFileAsync(url, to, options = {}, uuid) {
        const progress = uuid == null ? null : (data) => emitOn('FileSystem', 'downloadProgress', { uuid, data });
        return freshTask(modernDownloads, uuid, (task) => download(task, url, to.uri, to._d, options, progress, 'static')).result;
      },
      cancelDownloadAsync(uuid) { stop(modernDownloads.get(uuid), 'cancel'); },
    },
    legacy: {
      async downloadAsync(url, uri, options = {}) {
        return download({}, url, uri, false, options, null, 'legacy');
      },
      async uploadAsync(url, uri, options = {}) {
        return upload({}, url, uri, options, null, true);
      },
      async uploadTaskStartAsync(url, uri, uuid, options = {}) {
        return freshTask(legacyUploads, uuid, (task) => upload(task, url, uri, options, ({ bytesSent, totalBytes }) =>
          emitOn('ExponentFileSystem', uploadEvent, { uuid, data: { totalBytesSent: bytesSent, totalBytesExpectedToSend: totalBytes } }), true)).result;
      },
      async downloadResumableStartAsync(url, uri, uuid, options = {}, resumeData) {
        return freshTask(legacyDownloads, uuid, (task) => download(task, url, uri, false, options, ({ bytesWritten, totalBytes }) =>
          emitOn('ExponentFileSystem', downloadEvent, { uuid, data: { totalBytesWritten: bytesWritten, totalBytesExpectedToWrite: totalBytes } }), 'legacy', resumeData)).result;
      },
      async downloadResumablePauseAsync(uuid) { return pause(legacyDownloads.get(uuid)); },
      async networkTaskCancelAsync(uuid) { stop(legacyDownloads.get(uuid) ?? legacyUploads.get(uuid), 'cancel'); },
    },
  };
};
