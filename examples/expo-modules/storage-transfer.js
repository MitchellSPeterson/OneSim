// Headless Metro entry used by run-storage-transfer.mjs.
import { registerRootComponent } from 'expo';
import { Directory, File, Paths, UploadType } from 'expo-file-system';
import * as Legacy from 'expo-file-system/legacy';
import * as SQLite from 'expo-sqlite';
import { Linking } from 'react-native';

registerRootComponent(() => null);

function expect(condition, message) {
  if (!condition) throw new Error(message);
}

async function probe() {
  const base = await Linking.getInitialURL();
  expect(base, 'Missing test server URL');
  const db = await SQLite.openDatabaseAsync('probe #א.db');
  try {
    await db.execAsync('CREATE TABLE IF NOT EXISTS receipts (id INTEGER PRIMARY KEY, value TEXT, payload BLOB)');
    const prior = await db.getFirstAsync('SELECT value, payload FROM receipts');
    if (prior) {
      expect(prior.value === 'שלום' && prior.payload[1] === 255, 'SQLite did not preserve the row across reload');
      const saved = new File(Paths.document, 'binary.bin');
      expect(saved.bytesSync()[1] === 255, 'Download did not survive reload');
      console.info('OneSim storage transfer reloaded');
      return;
    }

    const directory = new Directory(Paths.document);
    let written = 0;
    const file = await File.downloadFileAsync(base + '/download', directory, {
      headers: { 'X-OneSim-Probe': 'download' },
      onProgress: ({ bytesWritten }) => { written = bytesWritten; },
    });
    const bytes = await file.bytes();
    expect(file.name === 'binary.bin' && bytes.length === 3 && bytes[1] === 255 && written === 3, 'Invalid downloaded file or progress');
    const upload = file.createUploadTask(base + '/upload', { uploadType: UploadType.BINARY_CONTENT, httpMethod: 'PUT' });
    const response = await upload.uploadAsync();
    expect(response.status === 201 && response.body === 'uploaded' && upload.state === 'completed', 'Invalid upload response');
    const legacyFile = new File(Paths.cache, 'legacy.bin');
    const legacy = await Legacy.downloadAsync(base + '/download', legacyFile.uri, { md5: true, headers: { 'X-OneSim-Probe': 'download' } });
    expect(legacy.status === 200 && legacyFile.bytesSync()[1] === 255 && legacy.md5.length === 32, 'Invalid legacy download');

    await db.withExclusiveTransactionAsync(async (tx) => {
      await tx.runAsync('INSERT INTO receipts VALUES (?1, $value, $payload)', {
        '?1': 1, $value: 'שלום', $payload: bytes,
      });
    });
    const statement = await db.prepareAsync('SELECT id, value, payload FROM receipts WHERE id = ?');
    try {
      const row = await (await statement.executeAsync([1])).getFirstAsync();
      expect(row.id === 1 && row.value === 'שלום' && row.payload[1] === 255, 'Invalid SQLite row');
    } finally {
      await statement.finalizeAsync();
    }
  } finally {
    await db.closeAsync();
  }
  console.info('OneSim storage transfer ready');
}

probe().catch((error) => console.error('OneSim storage transfer failed', error.stack || error.message));
