'use strict';
const fs = require('node:fs');
const path = require('node:path');
const { randomUUID } = require('node:crypto');
const { URL, pathToFileURL } = require('node:url');

// SQLite numbers are exposed to Expo as JS numbers, including results outside the safe integer range.
const rowValues = (row) => row?.map((value) => typeof value === 'bigint' ? Number(value) : value) ?? null;
const sidecars = ['', '-journal', '-wal', '-shm'];
const openOptions = (options) => JSON.stringify([
  !!options.enableChangeListener, !!options.useNewConnection, options.finalizeUnusedStatementsBeforeClosing !== false,
]);

// SQLite numbers anonymous placeholders in order, lets ?NNN address a specific slot, and reuses
// slots for repeated named placeholders. Node skips named slots when binding positional arguments.
function positionalBindings(sql, values) {
  const tokens = /--[^\n]*|\/\*[\s\S]*?(?:\*\/|$)|'(?:[^']|'')*'|"(?:[^"]|"")*"|`(?:[^`]|``)*`|\[[^\]]*\]|[a-z_\u0080-\uFFFF][\w$\u0080-\uFFFF]*|\?\d*|[:@$][\w$\u0080-\uFFFF]+(?:::[\w$\u0080-\uFFFF]*)*(?:\([^\s)]*\))?/gi;
  const named = Object.create(null);
  const names = new Map();
  const slots = [];
  let count = 0;
  for (const [token] of sql.matchAll(tokens)) {
    if (token === '?') {
      count += 1;
    } else if (token[0] === '?') {
      count = Math.max(count, Number(token.slice(1)));
    } else if (':@$'.includes(token[0]) && !names.has(token)) {
      slots[++count] = token;
      names.set(token, count);
    }
  }
  const positional = [];
  const last = Object.keys(values).reduce((max, index) => Math.max(max, Number(index)), -1);
  const lastBound = Math.min(count, last + 1);
  for (let i = 1; i <= lastBound; i++) {
    const value = values[i - 1] ?? null;
    if (slots[i]) named[slots[i]] = value;
    else positional.push(value);
  }
  return [named, ...positional];
}

module.exports = function createSQLite({ unsupported, expo: { SharedObject } }, files) {
  const missing = (method) => unsupported('ExpoSQLite', method, 'expo-sqlite');
  const connections = new Set();
  const handles = new WeakMap();
  const statements = new WeakMap();
  const sessions = new WeakMap();
  const defaultDatabaseDirectory = path.join(files.documentsPath, 'SQLite');
  let engine;

  function sqlite() {
    if (!engine) {
      try { engine = require('node:sqlite'); } catch (_) { throw missing('SQLite requires Node.js 24.10 or later'); }
    }
    if (!engine.DatabaseSync.prototype.setAuthorizer) throw missing('SQLite requires Node.js 24.10 or later');
    return engine;
  }

  function databasePath(name) {
    if (name === ':memory:') return name;
    const url = name.startsWith('file:') ? new URL(name) : pathToFileURL(name);
    const file = files.local(url, true);
    for (const suffix of sidecars.slice(1)) files.local(pathToFileURL(file + suffix), true);
    return file;
  }

  function ensureDatabasePathExistsSync(name) {
    const file = databasePath(name);
    if (file !== ':memory:') fs.mkdirSync(path.dirname(file), { recursive: true });
    return file;
  }

  function state(handle) {
    const connection = handles.get(handle);
    if (!connection || !connection.db.isOpen) throw new Error('SQLite database is closed');
    return connection;
  }

  function authorize(action, arg1, arg2) {
    const { constants: codes } = sqlite();
    if (action === codes.SQLITE_ATTACH) {
      // SQLite reports an empty filename for VACUUM and null for a computed/bound filename.
      if (arg1 === '' || arg1 === ':memory:') return codes.SQLITE_OK;
      if (!arg1 || !path.isAbsolute(arg1) || path.resolve(arg1) !== arg1) return codes.SQLITE_DENY;
      try { databasePath(arg1); return codes.SQLITE_OK; }
      catch (_) { return codes.SQLITE_DENY; }
    }
    if (action === codes.SQLITE_PRAGMA && arg2 !== null &&
        ['temp_store_directory', 'data_store_directory'].includes(arg1.toLowerCase())) return codes.SQLITE_DENY;
    return codes.SQLITE_OK;
  }

  function reset(cursor) {
    cursor.iterator?.return();
    cursor.iterator = undefined;
  }

  function finalize(cursor) {
    reset(cursor);
    cursor.statement.close?.();
    cursor.owner.statements.delete(cursor);
    cursor.statement = undefined;
  }

  function prepareMetadata(db) {
    const statement = db.prepare('SELECT changes() AS changes, last_insert_rowid() AS lastInsertRowId');
    statement.setReadBigInts(true);
    return statement;
  }

  class NativeDatabase extends SharedObject {
    constructor(name, options = {}, serializedData) {
      super();
      const { DatabaseSync } = sqlite();
      if (options.enableChangeListener) throw missing('enableChangeListener');
      const file = ensureDatabasePathExistsSync(name);
      const key = openOptions(options);
      if (!options.useNewConnection && serializedData == null) {
        const existing = [...connections].find((entry) => entry.file === file && entry.key === key && entry.cacheable);
        if (existing) {
          existing.refs += 1;
          handles.set(this, existing);
          return;
        }
      }
      const db = new DatabaseSync(file, { enableForeignKeyConstraints: false, enableDoubleQuotedStringLiterals: true });
      try {
        if (serializedData != null) {
          if (!db.deserialize) throw missing('deserializeSync requires Node.js 24.16 or later');
          db.deserialize(asDatabaseImage(serializedData));
        }
        db.setAuthorizer(authorize);
        const connection = {
          file, key, db, metadata: prepareMetadata(db), refs: 1, cacheable: serializedData == null,
          finalizeOnClose: options.finalizeUnusedStatementsBeforeClosing !== false,
          statements: new Set(), sessions: new Set(), backups: 0,
        };
        handles.set(this, connection);
        connections.add(connection);
      } catch (error) {
        db.close();
        throw error;
      }
    }

    initSync() { state(this); }
    closeSync() {
      const connection = state(this);
      if (connection.refs === 1) {
        if (connection.backups) throw new Error('SQLite database has a backup in progress');
        if (!connection.finalizeOnClose && connection.statements.size) throw new Error('SQLite database has unfinalized statements');
        for (const cursor of connection.statements) finalize(cursor);
        for (const session of connection.sessions) closeSession(session);
        connection.db.close();
        connections.delete(connection);
      }
      connection.refs -= 1;
      handles.delete(this);
    }
    isInTransactionSync() { return state(this).db.isTransaction; }
    execSync(source) { state(this).db.exec(source); }
    prepareSync(nativeStatement, source) {
      const owner = state(this);
      const statement = owner.db.prepare(source);
      statement.setReturnArrays(true);
      statement.setReadBigInts(true);
      statement.setAllowBareNamedParameters(false);
      statement.setAllowUnknownNamedParameters(true);
      const cursor = { owner, statement, args: [] };
      statements.set(nativeStatement, cursor);
      owner.statements.add(cursor);
    }
    serializeSync(name) {
      const { db } = state(this);
      if (!db.serialize) throw missing('serializeSync requires Node.js 24.16 or later');
      return db.serialize(name);
    }
    createSessionSync(nativeSession, name) {
      const owner = state(this);
      const schemas = owner.db.prepare('PRAGMA database_list');
      let exists;
      try { exists = schemas.all().some(({ name: schema }) => schema === name); }
      finally { schemas.close?.(); }
      if (!exists) {
        throw new Error(`Unknown database: ${name}`);
      }
      const session = { owner, name, trackers: new Map() };
      owner.sessions.add(session);
      sessions.set(nativeSession, session);
    }

    interruptSync() { throw missing('interruptSync'); }
    loadExtensionSync() { throw missing('loadExtensionSync'); }
  }

  function cursorFor(statement, handle) {
    const cursor = statements.get(statement);
    if (!cursor?.statement) throw new Error('SQLite statement is finalized');
    if (handle && state(handle) !== cursor.owner) throw new Error('SQLite statement belongs to another database');
    return cursor;
  }

  class NativeStatement extends SharedObject {
    runSync(handle, params, blobs, positional) {
      const cursor = cursorFor(this, handle);
      reset(cursor);
      const values = Object.assign(Object.create(null), params);
      // Resetting has to reuse the original bind values even if the caller mutates a blob.
      for (const [key, blob] of Object.entries(blobs)) values[key] = asBytes(blob).slice();
      cursor.args = positional ? positionalBindings(cursor.statement.sourceSQL, values) : [values];
      const firstRowValues = this.stepSync(handle) ?? [];
      const { changes, lastInsertRowId } = cursor.owner.metadata.get();
      return { changes: Number(changes), lastInsertRowId: Number(lastInsertRowId), firstRowValues };
    }
    stepSync(handle) {
      const cursor = cursorFor(this, handle);
      if (cursor.iterator === null) return null;
      cursor.iterator ??= cursor.statement.iterate(...cursor.args);
      const { done, value } = cursor.iterator.next();
      if (done) cursor.iterator = null;
      return rowValues(value);
    }
    getAllSync(handle) {
      const rows = [];
      for (let row; (row = this.stepSync(handle)) !== null;) rows.push(row);
      return rows;
    }
    getColumnNamesSync() { return cursorFor(this).statement.columns().map(({ name }) => name); }
    resetSync(handle) { reset(cursorFor(this, handle)); }
    finalizeSync(handle) { finalize(cursorFor(this, handle)); }
  }

  function closeSession(session) {
    for (const tracker of session.trackers.values()) tracker.close();
    session.trackers.clear();
    session.owner.sessions.delete(session);
  }

  function sessionFor(session, handle) {
    const owner = state(handle);
    const entry = sessions.get(session);
    if (entry?.owner !== owner || !owner.sessions.has(entry)) throw new Error('SQLite session is closed');
    return entry;
  }

  class NativeSession extends SharedObject {
    attachSync(handle, table) {
      const { owner, name, trackers } = sessionFor(this, handle);
      if (trackers.has(null) || trackers.has(table)) return;
      if (table == null && trackers.size) throw missing('NativeSession.attachSync (all tables after selected tables)');
      trackers.set(table ?? null, owner.db.createSession({ db: name, ...(table != null && { table }) }));
    }
    enableSync() { throw missing('NativeSession.enableSync'); }
    closeSync(handle) { closeSession(sessionFor(this, handle)); }
    createChangesetSync(handle) {
      const { trackers } = sessionFor(this, handle);
      const changesets = [...trackers.values()].map((tracker) => tracker.changeset());
      const size = changesets.reduce((sum, changeset) => sum + changeset.length, 0);
      const changeset = new Uint8Array(size);
      let offset = 0;
      for (const chunk of changesets) {
        changeset.set(chunk, offset);
        offset += chunk.length;
      }
      return changeset.buffer;
    }
    applyChangesetSync(handle, changeset) {
      const { db } = state(handle);
      const { constants } = sqlite();
      const applied = db.applyChangeset(asBytes(changeset), {
        onConflict: (reason) => reason === constants.SQLITE_CHANGESET_DATA || reason === constants.SQLITE_CHANGESET_CONFLICT
          ? constants.SQLITE_CHANGESET_REPLACE : constants.SQLITE_CHANGESET_ABORT,
      });
      if (!applied) throw new Error('Unable to apply SQLite changeset');
    }
    createInvertedChangesetSync() { throw missing('NativeSession.createInvertedChangesetSync'); }
    invertChangesetSync() { throw missing('NativeSession.invertChangesetSync'); }
  }

  function asBytes(data) {
    return ArrayBuffer.isView(data) ? new Uint8Array(data.buffer, data.byteOffset, data.byteLength) : new Uint8Array(data);
  }

  function asDatabaseImage(data) {
    const bytes = asBytes(data);
    // An image serialized from a WAL database has both format bytes set to 2; in-memory databases
    // cannot open a WAL file. SQLite recommends changing these bytes before deserializing.
    if (bytes[18] !== 2 || bytes[19] !== 2) return bytes;
    const image = bytes.slice();
    image[18] = image[19] = 1;
    return image;
  }

  function deleteDatabaseSync(name) {
    const file = databasePath(name);
    if ([...connections].some((connection) => connection.file === file)) throw new Error('Cannot delete an open SQLite database');
    if (file !== ':memory:') for (const suffix of sidecars) fs.rmSync(file + suffix, { force: true });
  }

  function backupDatabaseSync(destination, destinationName, source, sourceName) {
    const dst = state(destination);
    const src = state(source);
    if (dst === src) throw new Error('Cannot back up a SQLite connection into itself');
    if (dst.db.location(destinationName) || !dst.db.deserialize) throw missing('backupDatabaseSync (file destination)');
    if (dst.db.isTransaction) throw new Error('SQLite destination has an active transaction');
    const image = asDatabaseImage(source.serializeSync(sourceName));
    for (const cursor of dst.statements) finalize(cursor);
    // Deserialization issues an internal ATTACH for the schema name, which is already open.
    dst.db.setAuthorizer(null);
    try { dst.db.deserialize(image, { dbName: destinationName }); }
    finally {
      dst.db.setAuthorizer(authorize);
      dst.metadata = prepareMetadata(dst.db);
    }
  }

  async function backupDatabaseAsync(destination, destinationName, source, sourceName) {
    const dst = state(destination);
    const src = state(source);
    if (dst === src) throw new Error('Cannot back up a SQLite connection into itself');
    if (dst.db.isTransaction) throw new Error('SQLite destination has an active transaction');
    const file = dst.db.location(destinationName);
    if (!file) return backupDatabaseSync(destination, destinationName, source, sourceName);
    if (src.db.location(sourceName) === file) throw new Error('Cannot back up a SQLite database into itself');
    src.backups += 1;
    dst.backups += 1;
    try { await sqlite().backup(src.db, databasePath(file), { source: sourceName }); }
    finally { src.backups -= 1; dst.backups -= 1; }
  }

  async function importAssetDatabaseAsync(name, asset, overwrite) {
    const destination = ensureDatabasePathExistsSync(name);
    if (destination === ':memory:') throw new Error('Cannot import an asset into an in-memory database');
    if (fs.existsSync(destination) && !overwrite) return;
    const source = files.local(asset.startsWith('file:') ? new URL(asset) : pathToFileURL(asset));
    if (source === destination) return;
    if ([...connections].some((connection) => connection.file === destination)) throw new Error('Cannot replace an open SQLite database');
    const temp = path.join(path.dirname(destination), '.import-' + randomUUID());
    try {
      fs.copyFileSync(source, temp, fs.constants.COPYFILE_EXCL);
      for (const suffix of sidecars.slice(1)) fs.rmSync(destination + suffix, { force: true });
      fs.renameSync(temp, destination);
    } finally {
      fs.rmSync(temp, { force: true });
    }
  }

  // Expo's JS package already implements the public helpers, transactions, and result iterators.
  // The promise entry points adapt the same engine calls used by the synchronous ones.
  function addAsyncMethods(object, names) {
    for (const name of names) object[name + 'Async'] = async function (...args) { return this[name + 'Sync'](...args); };
    return object;
  }
  addAsyncMethods(NativeDatabase.prototype, ['init', 'close', 'isInTransaction', 'exec', 'prepare', 'serialize', 'createSession', 'loadExtension']);
  addAsyncMethods(NativeStatement.prototype, ['run', 'step', 'getAll', 'getColumnNames', 'reset', 'finalize']);
  addAsyncMethods(NativeSession.prototype, ['attach', 'enable', 'close', 'createChangeset', 'applyChangeset', 'createInvertedChangeset', 'invertChangeset']);

  return {
    name: 'ExpoSQLite', package: 'expo-sqlite', kind: 'expo', status: 'implemented', events: ['onDatabaseChange'],
    constants: { defaultDatabaseDirectory, bundledExtensions: {} },
    methods: addAsyncMethods({
      NativeDatabase, NativeStatement, NativeSession, ensureDatabasePathExistsSync, deleteDatabaseSync,
      backupDatabaseSync, backupDatabaseAsync, importAssetDatabaseAsync,
    }, ['ensureDatabasePathExists', 'deleteDatabase']),
  };
};
