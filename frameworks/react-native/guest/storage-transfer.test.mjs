import { test } from 'node:test';
import assert from 'node:assert/strict';
import { EventEmitter, once } from 'node:events';
import { createServer } from 'node:http';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import createRegistry from './modules.js';
import http from './http.js';

function session(t, platform = 'ios') {
  const dataDir = mkdtempSync(join(tmpdir(), 'onesim-modules-'));
  t.after(() => rmSync(dataDir, { recursive: true, force: true }));
  let generation = 0;
  const create = () => {
    const transport = http.createFetch((message) => setImmediate(() => supervisor.receive(message)));
    const supervisor = http.createFetchSupervisor((message) => setImmediate(() => transport.receive(message)));
    t.after(() => supervisor.close());
    return createRegistry({ worklets: { modules: {} }, guard: (fn) => fn }, {
      cfg: { dataDir, platform, generation: generation++ },
      expo: { SharedObject: EventEmitter, SharedRef: EventEmitter, NativeModule: EventEmitter },
      unsupported: (module, method) => new Error(`${module}.${method} unavailable`),
      nfetch: transport.request,
      log() {},
    }).expoModules;
  };
  return { dataDir, create, modules: create() };
}

test('SQLite keeps a real database across registry reloads', async (t) => {
  const { modules, create } = session(t);
  const sqlite = modules.ExpoSQLite;
  const file = join(sqlite.defaultDatabaseDirectory, 'עברית', 'a #.db');
  const db = new sqlite.NativeDatabase(file);
  await db.initAsync();
  db.execSync('CREATE TABLE notes (id INTEGER PRIMARY KEY, text, payload)');
  const stmt = new sqlite.NativeStatement();
  await db.prepareAsync(stmt, 'INSERT INTO notes VALUES (NULL, $text, $bytes) RETURNING id');
  assert.deepEqual(await stmt.runAsync(db, { $text: 'שלום 🌱' }, { $bytes: new Uint8Array([0, 255]) }, false), {
    changes: 0, lastInsertRowId: 1, firstRowValues: [1],
  });
  await stmt.finalizeAsync(db);
  await db.closeAsync();

  const next = create().ExpoSQLite;
  const reopened = new next.NativeDatabase(file);
  const query = new next.NativeStatement();
  reopened.prepareSync(query, 'SELECT text, payload FROM notes');
  assert.deepEqual(query.getColumnNamesSync(), ['text', 'payload']);
  assert.deepEqual(query.runSync(reopened, {}, {}, true).firstRowValues, ['שלום 🌱', new Uint8Array([0, 255])]);
  assert.equal(query.stepSync(reopened), null);
  reopened.closeSync();
  await next.deleteDatabaseAsync(file);
});

test('modern and legacy downloads share the session sandbox', async (t) => {
  const { modules, dataDir } = session(t);
  const server = createServer((req, res) => {
    assert.equal(req.headers['x-test'], 'yes');
    res.writeHead(200, { 'Content-Disposition': "attachment; filename*=UTF-8''%D7%90.bin", 'Content-Type': 'application/octet-stream' });
    res.end(Buffer.from([0, 255]));
  }).listen(0, '127.0.0.1');
  t.after(() => server.close());
  await once(server, 'listening');
  const url = `http://127.0.0.1:${server.address().port}/fallback.bin`;
  const fileSystem = modules.FileSystem;
  const directory = new fileSystem.FileSystemDirectory(fileSystem.cacheDirectory);
  const progress = [];
  fileSystem.on('downloadProgress', (event) => progress.push(event));
  const uri = await fileSystem.downloadFileAsync(url, directory, { headers: { 'X-Test': 'yes' } }, 'modern');
  assert.match(decodeURI(uri), /א\.bin$/);
  assert.deepEqual(new fileSystem.FileSystemFile(uri).bytesSync(), new Uint8Array([0, 255]));
  assert.equal(progress.at(-1).data.bytesWritten, 2);
  await assert.rejects(fileSystem.downloadFileAsync(url, directory, { headers: { 'X-Test': 'yes' } }), /exists/i);
  const dest = new URL('legacy', fileSystem.documentDirectory).href;
  const result = await modules.ExponentFileSystem.downloadAsync(url, dest, { headers: { 'X-Test': 'yes' }, md5: true });
  assert.equal(result.status, 200);
  assert.equal(result.mimeType, 'application/octet-stream');
  assert.equal(result.md5, 'd07d34efac6328007ad67c7e0a985e00');
  const outside = new fileSystem.FileSystemFile(pathToFileURL(join(dataDir, 'outside')).href);
  await assert.rejects(fileSystem.downloadFileAsync(url, outside), /permission/i);
});

function query(sqlite, db, source, params = {}, blobs = {}, positional = true) {
  const statement = new sqlite.NativeStatement();
  db.prepareSync(statement, source);
  try {
    const { firstRowValues } = statement.runSync(db, params, blobs, positional);
    return firstRowValues;
  } finally {
    statement.finalizeSync(db);
  }
}

test('SQLite binds numbered and named values by position and resets to the first row', (t) => {
  const { modules } = session(t);
  const sqlite = modules.ExpoSQLite;
  const db = new sqlite.NativeDatabase(':memory:', { finalizeUnusedStatementsBeforeClosing: false });
  const stmt = new sqlite.NativeStatement();
  db.prepareSync(stmt, `-- ?999
    SELECT :א AS label, ?4 AS value, ? AS extra, ':ignored ?' AS literal, :א AS repeated, ?2 AS sparse
    UNION ALL SELECT 'next', -2.5, NULL, '', '', 9223372036854775807`);
  assert.deepEqual(stmt.runSync(db, { 0: 'שלום', 1: -7, 3: 0, 4: null, 9000: 'extra' }, {}, true).firstRowValues,
    ['שלום', 0, null, ':ignored ?', 'שלום', -7]);
  assert.deepEqual(stmt.getAllSync(db), [['next', -2.5, null, '', '', Number(9223372036854775807n)]]);
  stmt.resetSync(db);
  assert.equal(stmt.stepSync(db)[0], 'שלום');
  assert.equal(stmt.stepSync(db)[0], 'next');
  assert.equal(stmt.stepSync(db), null);
  assert.throws(() => db.closeSync(), /unfinalized/);
  stmt.finalizeSync(db);
  assert.throws(() => stmt.getColumnNamesSync(), /finalized/);
  assert.deepEqual(query(sqlite, db, 'SELECT typeof($empty), length($empty), length(?4)', {}, {
    $empty: new Uint8Array(), '?4': new Uint8Array([7, 9, 10]).subarray(1, 2).buffer.slice(1, 2),
  }, false), ['blob', 0, 1]);
  db.closeSync();
});

test('SQLite isolates files, transactions, and connection lifetimes', async (t) => {
  const { modules, dataDir } = session(t);
  const sqlite = modules.ExpoSQLite;
  const file = join(sqlite.defaultDatabaseDirectory, 'scope.db');
  const db = new sqlite.NativeDatabase(file);
  const same = new sqlite.NativeDatabase(pathToFileURL(file).href);
  const independent = new sqlite.NativeDatabase(file, { useNewConnection: true });
  db.execSync('PRAGMA journal_mode = WAL; CREATE TABLE notes (id INTEGER PRIMARY KEY)');
  await db.execAsync('BEGIN; INSERT INTO notes VALUES (17)');
  assert.equal(same.isInTransactionSync(), true);
  assert.deepEqual(query(sqlite, same, 'SELECT count(*) FROM notes'), [1]);
  assert.deepEqual(query(sqlite, independent, 'SELECT count(*) FROM notes'), [0]);
  assert.throws(() => sqlite.deleteDatabaseSync(file), /open/);
  await db.execAsync('ROLLBACK');
  assert.equal(await same.isInTransactionAsync(), false);
  assert.deepEqual(query(sqlite, same, 'SELECT count(*) FROM notes'), [0]);
  const outside = join(dataDir, 'outside.db');
  assert.throws(() => new sqlite.NativeDatabase(outside), /permission/i);
  assert.throws(() => db.execSync(`ATTACH DATABASE '${outside}' AS bad`), /authoriz/i);
  assert.throws(() => db.execSync(`VACUUM INTO '${outside}'`), /authoriz/i);
  assert.throws(() => query(sqlite, db, 'ATTACH DATABASE ? AS bad', { 0: outside }), /authoriz/i);
  db.execSync(`ATTACH DATABASE '${join(sqlite.defaultDatabaseDirectory, 'valid.db')}' AS extra; CREATE TABLE extra.allowed (x)`);
  assert.equal(query(sqlite, db, 'SELECT count(*) FROM extra.allowed')[0], 0);
  await db.closeAsync();
  assert.throws(() => db.execSync('SELECT 1'), /closed/);
  same.closeSync();
  independent.closeSync();
  sqlite.deleteDatabaseSync(file);
  const empty = new sqlite.NativeDatabase(file);
  assert.throws(() => query(sqlite, empty, 'SELECT id FROM notes'), /no such table/);
  empty.closeSync();
});

test('SQLite serializes WAL data, backs up files and imports database assets', async (t) => {
  const { modules } = session(t);
  const sqlite = modules.ExpoSQLite;
  const sourcePath = join(sqlite.defaultDatabaseDirectory, 'source.db');
  const source = new sqlite.NativeDatabase(sourcePath);
  source.execSync("PRAGMA journal_mode = WAL; CREATE TABLE data (x); INSERT INTO data VALUES ('from WAL')");
  const path = join(sqlite.defaultDatabaseDirectory, 'backup.db');
  const target = new sqlite.NativeDatabase(path);
  await sqlite.backupDatabaseAsync(target, 'main', source, 'main');
  assert.deepEqual(query(sqlite, target, 'SELECT x FROM data'), ['from WAL']);

  if (Number(process.versions.node.split('.')[1]) >= 16 || Number(process.versions.node.split('.')[0]) > 24) {
    const bytes = await source.serializeAsync('main');
    const restored = new sqlite.NativeDatabase(':memory:', {}, bytes);
    assert.deepEqual(query(sqlite, restored, 'SELECT x FROM data'), ['from WAL']);
    const clone = new sqlite.NativeDatabase(':memory:');
    sqlite.backupDatabaseSync(clone, 'main', source, 'main');
    assert.deepEqual(query(sqlite, clone, 'SELECT x FROM data'), ['from WAL']);
    clone.closeSync();
    restored.closeSync();
  }

  source.closeSync();
  target.closeSync();
  const importedPath = join(sqlite.defaultDatabaseDirectory, 'assets', 'copy.db');
  await sqlite.importAssetDatabaseAsync(importedPath, pathToFileURL(path).href, false);
  const imported = new sqlite.NativeDatabase(importedPath);
  assert.deepEqual(query(sqlite, imported, 'SELECT x FROM data'), ['from WAL']);
  imported.closeSync();
});

test('SQLite changesets track a selected table and apply to another database', async (t) => {
  const { modules } = session(t);
  const sqlite = modules.ExpoSQLite;
  const source = new sqlite.NativeDatabase(':memory:');
  const target = new sqlite.NativeDatabase(':memory:', { useNewConnection: true });
  for (const db of [source, target]) db.execSync('CREATE TABLE selected (id INTEGER PRIMARY KEY, value); CREATE TABLE ignored (id INTEGER PRIMARY KEY)');
  const tracker = new sqlite.NativeSession();
  await source.createSessionAsync(tracker, 'main');
  assert.equal((await tracker.createChangesetAsync(source)).byteLength, 0);
  await tracker.attachAsync(source, 'selected');
  await source.execAsync("INSERT INTO selected VALUES (1, 'tracked'); INSERT INTO ignored VALUES (1)");
  await tracker.applyChangesetAsync(target, await tracker.createChangesetAsync(source));
  assert.deepEqual(query(sqlite, target, 'SELECT value FROM selected'), ['tracked']);
  assert.deepEqual(query(sqlite, target, 'SELECT count(*) FROM ignored'), [0]);
  await tracker.closeAsync(source);
  target.closeSync();
  source.closeSync();
});

async function serve(t, handler) {
  const server = createServer(handler).listen(0, '127.0.0.1');
  await once(server, 'listening');
  t.after(() => { server.closeAllConnections(); server.close(); });
  return `http://127.0.0.1:${server.address().port}`;
}

test('downloads cancel, preserve existing files on failure and refuse symlinks', async (t) => {
  const { modules, dataDir } = session(t);
  const fs = modules.FileSystem;
  const destination = new fs.FileSystemFile(new URL('result.bin', fs.documentDirectory).href);
  const url = await serve(t, (req, res) => {
    if (req.url === '/missing') {
      res.writeHead(404);
      return res.end('missing');
    }
    if (req.url === '/slow') return res.write('partial');
    res.end('complete');
  });
  const event = once(fs, 'downloadProgress');
  const download = fs.downloadFileAsync(url + '/slow', destination, {}, 'cancellable');
  await event;
  fs.cancelDownloadAsync('cancellable');
  await assert.rejects(download);
  assert.equal(destination.exists, false);

  const destinations = await Promise.allSettled([
    fs.downloadFileAsync(url, destination), fs.downloadFileAsync(url, destination),
  ]);
  assert.equal(destinations.filter(({ status }) => status === 'fulfilled').length, 1);
  assert.equal(destination.textSync(), 'complete');
  await assert.rejects(fs.downloadFileAsync(url + '/missing', destination, { idempotent: true }), /404/);
  assert.equal(destination.textSync(), 'complete');
  const legacy = await modules.ExponentFileSystem.downloadAsync(url + '/missing', destination.uri);
  assert.equal(legacy.status, 404);
  assert.equal(legacy.mimeType, null);
  assert.equal(destination.textSync(), 'missing');

  const { mkdirSync, symlinkSync } = await import('node:fs');
  const outside = join(dataDir, 'outside');
  mkdirSync(outside);
  symlinkSync(outside, new URL('link', fs.documentDirectory), 'dir');
  const viaSymlink = new fs.FileSystemFile(new URL('link/sneak.bin', fs.documentDirectory).href);
  await assert.rejects(fs.downloadFileAsync(url, viaSymlink), /permission/i);
  await assert.rejects(modules.ExponentFileSystem.uploadAsync(url, viaSymlink.uri), /permission/i);
  assert.throws(() => new modules.ExpoSQLite.NativeDatabase(new URL('link/db', fs.documentDirectory).href), /permission/i);
});

test('download resume data survives reload and sends the correct HTTP range', async (t) => {
  const { modules, create } = session(t);
  const file = new modules.FileSystem.FileSystemFile(new URL('resume.bin', modules.FileSystem.cacheDirectory).href);
  const ranges = [];
  const url = await serve(t, (req, res) => {
    if (!req.headers.range) {
      res.writeHead(200, { 'Content-Length': 8, ETag: '"v1"' });
      return res.write('abc');
    }
    ranges.push([req.headers.range, req.headers['if-range']]);
    res.writeHead(206, { 'Content-Range': 'bytes 3-7/8', 'Content-Length': 5, ETag: '"v1"' });
    res.end('defgh');
  });
  const task = new modules.FileSystem.FileSystemDownloadTask();
  const progress = once(task, 'progress');
  const download = task.start(url, file, { deferBackgroundSessionCompletion: true });
  await assert.rejects(task.acknowledgeBackgroundCompletionAsync(), /successful/);
  assert.deepEqual((await progress)[0], { bytesWritten: 3, totalBytes: 8 });
  const { resumeData } = await task.pause();
  assert.equal(await download, null);
  assert.equal(file.exists, false);

  const next = create();
  const restored = new next.FileSystem.FileSystemDownloadTask();
  const restoredFile = new next.FileSystem.FileSystemFile(file.uri);
  const uri = await restored.resume(url, restoredFile, resumeData, { sessionType: 'foreground' });
  assert.equal(uri, file.uri);
  assert.equal(restoredFile.textSync(), 'abcdefgh');
  assert.deepEqual(ranges, [['bytes=3-', '"v1"']]);
  await restored.acknowledgeBackgroundCompletionAsync();
  await restored.acknowledgeBackgroundCompletionAsync();
  const invalid = new next.FileSystem.FileSystemDownloadTask();
  await assert.rejects(invalid.resume(url, restoredFile, 'invalid'), /exists|resume data/i);
});

test('legacy download resumes by restarting when the server has no validator', async (t) => {
  const { modules } = session(t);
  let requests = 0;
  const ranges = [];
  const url = await serve(t, (req, res) => {
    ranges.push(req.headers.range);
    if (++requests === 1) return res.write('short');
    res.end('entire result');
  });
  const fs = modules.ExponentFileSystem;
  const dest = new URL('legacy-resume', fs.cacheDirectory).href;
  const progress = once(fs, 'expo-file-system.downloadProgress');
  const pending = fs.downloadResumableStartAsync(url, dest, 'pause');
  const [{ uuid, data }] = await progress;
  assert.equal(uuid, 'pause');
  assert.equal(data.totalBytesWritten, 5);
  assert.equal(data.totalBytesExpectedToWrite, -1);
  const { resumeData } = await fs.downloadResumablePauseAsync('pause');
  assert.equal(await pending, null);
  const result = await fs.downloadResumableStartAsync(url, dest, 'resume', { md5: true }, resumeData);
  assert.equal(result.status, 200);
  assert.equal(await fs.readAsStringAsync(dest), 'entire result');
  assert.deepEqual(ranges, [undefined, undefined]);
  await assert.rejects(fs.downloadResumablePauseAsync('unknown'), /not active/);
});

test('uploads stream bytes, replay redirects, and encode multipart fields', async (t) => {
  const { modules } = session(t);
  const modern = modules.FileSystem;
  const source = new modern.FileSystemFile(new URL('δοκιμή.bin', modern.documentDirectory).href);
  const payload = Buffer.alloc(2 * 1024 * 1024, 0xa5);
  payload[0] = 0;
  source.writeSync(payload);
  const requests = [];
  const url = await serve(t, async (req, res) => {
    const chunks = [];
    for await (const chunk of req) chunks.push(chunk);
    requests.push({ url: req.url, method: req.method, headers: req.headers, body: Buffer.concat(chunks) });
    if (req.url === '/redirect') res.writeHead(307, { Location: '/binary' });
    else res.writeHead(418, { 'X-Result': 'response', 'Content-Type': 'text/plain; charset=utf-8' });
    if (req.url === '/invalid-utf8') return res.end(Buffer.from([0, 255]));
    res.end('result');
  });
  const task = new modern.FileSystemUploadTask();
  const progress = [];
  task.on('progress', (event) => progress.push(event));
  const binary = await task.start(url + '/redirect', source, { httpMethod: 'PUT', headers: { 'X-Upload': 'binary' } });
  assert.equal(binary.status, 418);
  assert.equal(binary.headers['x-result'], 'response');
  assert.equal(binary.body, 'result');
  assert.deepEqual(requests.map(({ url, method }) => [url, method]), [['/redirect', 'PUT'], ['/binary', 'PUT']]);
  for (const request of requests) {
    assert.equal(request.headers['x-upload'], 'binary');
    assert.equal(Number(request.headers['content-length']), payload.length);
    assert.ok(request.body.equals(payload));
  }
  assert.ok(progress.length >= 1);
  assert.deepEqual(progress.at(-1), { bytesSent: payload.length, totalBytes: payload.length });

  const legacy = modules.ExponentFileSystem;
  const sent = [];
  legacy.on('expo-file-system.uploadProgress', (event) => sent.push(event));
  const uploaded = await legacy.uploadTaskStartAsync(url + '/multipart', source.uri, 'multipart', {
    uploadType: 1, httpMethod: 'PATCH', fieldName: 'document', mimeType: 'application/x-probe',
    parameters: { title: 'עברית', blank: '' },
  });
  assert.equal(uploaded.mimeType, 'text/plain');
  const multipart = requests.at(-1);
  const boundary = multipart.headers['content-type'].split('boundary=')[1];
  const body = multipart.body;
  assert.equal(multipart.method, 'PATCH');
  assert.ok(body.includes(Buffer.from(`--${boundary}\r\nContent-Disposition: form-data; name="title"\r\n\r\nעברית\r\n`)));
  assert.ok(body.includes(Buffer.from('name="blank"\r\n\r\n\r\n')));
  assert.ok(body.includes(Buffer.from('name="document"; filename="δοκιμή.bin"\r\nContent-Type: application/x-probe\r\n\r\n')));
  assert.ok(body.subarray(body.indexOf(payload), body.indexOf(payload) + payload.length).equals(payload));
  assert.ok(body.toString('latin1').endsWith(`\r\n--${boundary}--\r\n`));
  assert.deepEqual(sent.at(-1), { uuid: 'multipart', data: { totalBytesSent: body.length, totalBytesExpectedToSend: body.length } });
  assert.equal((await legacy.uploadAsync(url + '/invalid-utf8', source.uri)).body, null);
});

test('Android keeps the existing file APIs and diagnoses iOS-only transfers', async (t) => {
  const { modules } = session(t, 'android');
  const fs = modules.FileSystem;
  const file = new fs.FileSystemFile(new URL('android.txt', fs.cacheDirectory).href);
  file.writeSync('local');
  assert.equal(file.textSync(), 'local');
  assert.equal(modules.ExpoSQLite, undefined);
  assert.throws(() => new fs.FileSystemDownloadTask(), /unavailable/);
  await assert.rejects(fs.downloadFileAsync('https://example.com/', file), /unavailable/);
  await assert.rejects(modules.ExponentFileSystem.uploadAsync('https://example.com/', file.uri), /unavailable/);
});

test('legacy task cancellation resolves null and modern upload cancellation rejects', async (t) => {
  const { modules } = session(t);
  const module = modules.FileSystem;
  const legacy = modules.ExponentFileSystem;
  const source = new module.FileSystemFile(new URL('cancel.bin', module.documentDirectory).href);
  source.writeSync('upload bytes');
  const localCopy = new URL('legacy-copy', legacy.cacheDirectory).href;
  assert.equal(await legacy.downloadAsync(source.uri, localCopy), null);
  assert.equal(await legacy.readAsStringAsync(localCopy), 'upload bytes');

  const url = await serve(t, (req, res) => {
    if (req.method === 'GET') res.write('partial');
    else req.resume(); // Let the upload finish sending, then keep the response pending.
  });
  const downloadProgress = once(legacy, 'expo-file-system.downloadProgress');
  const pendingDownload = legacy.downloadResumableStartAsync(url, localCopy, 'download');
  await downloadProgress;
  await legacy.networkTaskCancelAsync('download');
  assert.equal(await pendingDownload, null);
  assert.equal(await legacy.readAsStringAsync(localCopy), 'upload bytes');

  const uploadProgress = once(legacy, 'expo-file-system.uploadProgress');
  const pendingUpload = legacy.uploadTaskStartAsync(url, source.uri, 'upload');
  await uploadProgress;
  await legacy.networkTaskCancelAsync('upload');
  assert.equal(await pendingUpload, null);

  const task = new module.FileSystemUploadTask();
  const progress = once(task, 'progress');
  const upload = task.start(url, source);
  await progress;
  task.cancel();
  await assert.rejects(upload);
});

test('download tasks create parent directories and replace completed files', async (t) => {
  const { modules } = session(t);
  const fs = modules.FileSystem;
  const dest = new fs.FileSystemFile(new URL('new/intermediate/value', fs.cacheDirectory).href);
  const url = await serve(t, (req, res) => res.end(req.url.slice(1)));
  await assert.rejects(fs.downloadFileAsync(url + '/static', dest), /directory/i);
  const download = () => new fs.FileSystemDownloadTask();
  assert.equal(await download().start(url + '/first', dest), dest.uri);
  assert.equal(dest.textSync(), 'first');
  assert.equal(await download().start(url + '/second', dest), dest.uri);
  assert.equal(dest.textSync(), 'second');
  await assert.rejects(fs.downloadFileAsync(url + '/static', dest), /exists/i);
  await fs.downloadFileAsync(url + '/idempotent', dest, { idempotent: true });
  assert.equal(dest.textSync(), 'idempotent');
});
