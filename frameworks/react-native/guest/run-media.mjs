import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import createRegistry from './modules.js';

const dataDir = mkdtempSync(join(tmpdir(), 'onesim-media-'));
const rt = { worklets: { modules: {} }, alerts: [], scheduleEmit() {}, guard: f => f };
class NativeModule {
  observers = new Set();
  emit(name, value) { for (const f of this.observers) f(value); }
  addListener(name, f) { this.observers.add(f); return { remove: () => this.observers.delete(f) }; }
}
const h = { cfg: { dataDir, platform: 'ios' }, expo: { NativeModule, SharedObject: class {}, SharedRef: class {} },
  node: {}, log() {}, sendEvent() {} };
try {
  const registry = createRegistry(rt, h);
  const picker = registry.expoModules.ExpoDocumentPicker;
  assert.ok(picker, 'iOS registers ExpoDocumentPicker');
  registry.simulate('documents', { files: [{ name: 'שלום %.txt', text: '', modified: 0 }] });
  const picking = picker.getDocumentAsync({ type: ['text/*'], copyToCacheDirectory: false });
  await assert.rejects(picker.getDocumentAsync({}), /in progress/i);
  function tap(label) {
    const layer = rt.alerts.at(-1);
    function find(n) {
      if (n.label?.text === label) return n.action;
      for (const child of n.children || (n.child ? [n.child] : [])) {
        const action = find(child);
        if (action != null) return action;
      }
    }
    const id = find(layer.layer.content);
    assert.ok(layer.run.has(id), label);
    rt.alerts.pop().run.get(id)();
  }
  tap('שלום %.txt');
  const { assets: [file] } = await picking;
  assert.equal(file.lastModified, 0);
  assert.equal(file.size, 0);
  assert.equal(readFileSync(new URL(file.uri)).length, 0);
  const pickerImage = registry.expoModules.ExponentImagePicker;
  assert.equal((await pickerImage.requestMediaLibraryPermissionsAsync(false)).accessPrivileges, 'all');
  const legacy = registry.expoModules.ExpoMediaLibrary;
  const next = registry.expoModules.ExpoMediaLibraryNext;
  const pickPhoto = pickerImage.launchImageLibraryAsync({});
  tap('Amber ridge.jpg');
  const photo = (await pickPhoto).assets[0];
  assert.equal(photo.type, 'image');
  const asset = await next.Asset.create(photo.uri);
  const album = await next.Album.create('旅行', [asset]);
  assert.equal(await album.getAssetCount(), 1);
  await asset.setFavorite(true);
  const [meta] = await new next.Query().album(album).eq('isFavorite', true).limit(1).exeForMetadata();
  assert.equal(meta.id, asset.id);
  const page = await legacy.getAssetsAsync({ album: album.id, first: 1 });
  assert.equal(page.assets[0].uri, asset.id);
  assert.equal(page.hasNextPage, false);
  assert.deepEqual(await new next.Query().limit(0).exe(), []);
  assert.throws(() => new next.Query().offset(-1), /offset/);
  await album.delete();
  assert.equal(await asset.getFavorite(), true);
  await asset.delete();
  await assert.rejects(asset.getFilename());
  assert.equal(legacy.getAssetContentUriAsync, undefined);
  assert.equal(pickerImage.getPendingResultAsync, undefined);
  const albumEvents = [];
  const listener = next.addListener('mediaLibraryDidChange', event => albumEvents.push(event));
  const libraryPhoto = await next.Asset.create(photo.uri);
  assert.deepEqual(albumEvents.at(-1).insertedAssets, [libraryPhoto.id]);
  await libraryPhoto.setFavorite(true);
  assert.deepEqual(albumEvents.at(-1).updatedAssets, [libraryPhoto.id]);
  const userAlbum = await next.Album.create('اختبار', [photo.uri]);
  const otherAlbum = await next.Album.create('اختبار', []);
  assert.notEqual(userAlbum.id, otherAlbum.id);
  await otherAlbum.add([libraryPhoto, libraryPhoto]);
  assert.equal(await otherAlbum.getAssetCount(), 1);
  assert.deepEqual((await libraryPhoto.getAlbums()).map(a => a.id), [otherAlbum.id]);
  await otherAlbum.removeAssets([libraryPhoto]);
  assert.equal(await otherAlbum.getAssetCount(), 0);
  assert.equal(await userAlbum.getType(), 'album');
  assert.equal(await userAlbum.getTitle(), 'اختبار');
  assert.ok((await next.Album.getAlbumsMetadata()).some(a => a.title === 'اختبار'));
  assert.ok((await next.Album.getSmartAlbums()).length);
  await next.Album.delete([userAlbum], true);
  assert.ok(albumEvents.at(-1).deletedAssets.length);
  await libraryPhoto.delete();
  assert.deepEqual(albumEvents.at(-1).deletedAssets, [libraryPhoto.id]);
  listener.remove();
  const count = albumEvents.length;
  await otherAlbum.delete();
  assert.equal(albumEvents.length, count);
  const ordered = pickerImage.launchImageLibraryAsync({ mediaTypes: [], allowsMultipleSelection: true, selectionLimit: 2, orderedSelection: true });
  tap('Blue inlet.png');
  tap('Amber ridge.jpg');
  assert.throws(() => tap('Violet dusk.webp'));
  tap('1. Blue inlet.png');
  tap('Violet dusk.webp');
  tap('Done');
  assert.deepEqual((await ordered).assets.map(f => f.fileName), ['Amber ridge.jpg', 'Violet dusk.webp']);
  const filtered = picker.getDocumentAsync({ type: ['application/missing'] });
  assert.throws(() => tap('שלום %.txt'));
  tap('Cancel');
  assert.deepEqual(await filtered, { canceled: true, assets: null });
  const movie = pickerImage.launchImageLibraryAsync({ mediaTypes: ['videos'] });
  assert.throws(() => tap('Amber ridge.jpg'));
  tap('Inlet study.mov');
  assert.equal((await movie).assets[0].duration, 1000);
  const pair = pickerImage.launchImageLibraryAsync({ mediaTypes: ['livePhotos'] });
  tap('Ridge in motion.jpg');
  assert.equal((await pair).assets[0].pairedVideoAsset.type, 'pairedVideo');
  const [live] = await new next.Query().contains('mediaSubtypes', 'livePhoto').exe();
  assert.match(await live.getLivePhotoVideoUri(), /\.mov$/);
  const [video] = await new next.Query().within('mediaType', ['video']).eq('duration', 1).exe();
  assert.equal(await video.getDuration(), 1000);
  assert.deepEqual(await new next.Query().within('mediaType', []).exe(), []);
  const [first] = await new next.Query().gte('width', 120).gt('height', 79).lt('height', 81).lte('width', 120)
    .orderBy({ key: 'creationTime', ascending: false }).orderBy('filename').offset(0).exe();
  const info = await first.getInfo();
  for (const [field, value] of [['getWidth', info.width], ['getHeight', info.height], ['getCreationTime', info.creationTime],
    ['getModificationTime', info.modificationTime], ['getMediaType', info.mediaType], ['getFilename', info.filename],
    ['getMediaSubtypes', info.mediaSubtypes], ['getIsInCloud', false], ['getShape', { width: info.width, height: info.height }]]) {
    assert.deepEqual(await first[field](), value);
  }
  assert.equal(await first.getUri({ version: 'original' }), await first.getUri({ version: 'current' }));
  const [amber] = (await new next.Query().exeForMetadata()).filter(a => a.filename === 'Amber ridge.jpg');
  const legacyInfo = await legacy.getAssetInfoAsync(amber.id.slice(5));
  assert.equal(legacyInfo.location.latitude, 37.3349);
  assert.equal(legacyInfo.exif.DateTimeOriginal, '2024:01:01 00:00:00');
  assert.ok(readFileSync(new URL(legacyInfo.localUri)).length);
  const firstPage = await legacy.getAssetsAsync({ first: 1, sortBy: ['creationTime ASC'], mediaType: ['all'] });
  assert.equal(firstPage.assets.length, 1);
  const lastPage = await legacy.getAssetsAsync({ first: 1e9, after: firstPage.endCursor, sortBy: ['creationTime ASC'], mediaType: ['all'] });
  assert.equal(lastPage.assets.length + 1, firstPage.totalCount);
  assert.equal(lastPage.hasNextPage, false);
  assert.deepEqual((await legacy.getAssetsAsync({ createdAfter: amber.creationTime, createdBefore: amber.creationTime })).assets, []);
  await assert.rejects(legacy.getAssetsAsync({ after: 'missing' }), /cursor/i);
  assert.equal(await legacy.getAssetInfoAsync('missing'), null);
  await assert.rejects(next.Asset.create('file:///outside-the-session.png'));
  await assert.rejects(pickerImage.launchCameraAsync({}), /permission/i);
  await pickerImage.requestCameraPermissionsAsync();
  const camera = await pickerImage.launchCameraAsync({ mediaTypes: ['videos'] });
  assert.equal(camera.assets[0].assetId, null);
  assert.equal(camera.assets[0].type, 'video');
  await assert.rejects(pickerImage.launchImageLibraryAsync({ allowsEditing: true, videoMaxDuration: 601 }), /600/);
  const storedCount = (await new next.Query().exe()).length;
  const reloaded = createRegistry(rt, h);
  assert.equal((await reloaded.expoModules.ExpoMediaLibraryNext.getPermissionsAsync()).granted, true);
  reloaded.simulate('medialibrary', { reset: true }, true);
  assert.equal((await new reloaded.expoModules.ExpoMediaLibraryNext.Query().exe()).length, storedCount);
  registry.simulate('permissions', { mediaLibrary: 'limited' });
  assert.equal((await pickerImage.getMediaLibraryPermissionsAsync()).accessPrivileges, 'limited');
  assert.equal((await legacy.getPermissionsAsync(true)).granted, true);
  const limited = next.presentPermissionsPicker();
  tap('Amber ridge.jpg'); tap('Done'); await limited;
  assert.equal((await new next.Query().exe()).length, 1);
  await assert.rejects(next.Album.getAll());
  registry.simulate('permissions', { mediaLibrary: 'denied', mediaLibraryWriteOnly: 'granted' });
  assert.equal((await next.requestPermissionsAsync()).canAskAgain, false);
  await legacy.saveToLibraryAsync(photo.uri);
  await assert.rejects(legacy.getAssetsAsync());
  registry.simulate('permissions', { mediaLibrary: 'granted' });
  registry.simulate('medialibrary', { reset: true });
  const empty = pickerImage.launchImageLibraryAsync({});
  const dismiss = rt.alerts.pop();
  dismiss.run.get(dismiss.layer.dismiss)();
  assert.equal((await empty).canceled, true);
  const bulk = Array.from({ length: 1001 }, (_, i) => ({ filename: i + '.jpg', width: 1, height: 1, creationTime: i }));
  registry.simulate('medialibrary', { add: bulk });
  assert.equal((await new next.Query().offset(1000).exe()).length, 1);
  assert.equal((await legacy.getAssetsAsync({ first: 2000 })).assets.length, 1001);
} finally { rmSync(dataDir, { recursive: true, force: true }); }
