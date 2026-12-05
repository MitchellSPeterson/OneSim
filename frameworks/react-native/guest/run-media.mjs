import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { spawnSync } from 'node:child_process';
import { cleanup, root, startMetro } from './lib.mjs';
import createRegistry from './modules.js';

if (process.argv.includes('--browser')) {
  try {
    const port = Number(process.env.ONESIM_MEDIA_TEST_PORT || 8256);
    await startMetro(join(root, 'examples/expo-media'), port);
    for (const steps of [
      ['--click', 'Choose photo', '--click', 'Amber ridge.jpg', '--expect', 'Photo selected'],
      ['--click', 'Choose documents', '--click', 'שלום.txt', '--click', 'Done', '--expect', '1 document selected', '--expect', 'שלום.txt'],
      ['--click', 'Find favorite videos', '--expect', '0 favorite videos'],
      ['--open-url', 'exp://localhost/--/crop-photo', '--click', 'Blue inlet.png',
        '--drag', '40,442,350,0', '--drag', '180,504,220,0', '--drag', '180,566,220,0',
        '--click', 'Use square crop', '--expect', '1 × 1'],
    ]) {
      const result = spawnSync(process.execPath, [join(root, 'web/test/expo.mjs'), '--metro', 'http://localhost:' + port,
        '--renderer', 'cpu', ...(process.env.SIMCORE_WEB_OUT ? ['--dir', process.env.SIMCORE_WEB_OUT] : []), ...steps], { stdio: 'inherit', timeout: 120000 });
      assert.equal(result.status, 0, steps.join(' '));
    }
  } finally { cleanup(); }
  process.exit(0);
}

const dataDir = mkdtempSync(join(tmpdir(), 'onesim-media-'));
const rt = { worklets: { modules: {} }, alerts: [], scheduleEmit() {}, guard: f => f };
class NativeModule {
  observers = new Set();
  emit(name, value) { for (const f of this.observers) f(value); }
  addListener(name, f) { this.observers.add(f); return { remove: () => this.observers.delete(f) }; }
}
const calls = [];
const h = { cfg: { dataDir, platform: 'ios' }, expo: { NativeModule, SharedObject: class {}, SharedRef: class {} },
  node: {}, log() {}, sendEvent(name, detail) { if (name === 'module.called') calls.push(detail); } };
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
    if (!layer.retain) rt.alerts.pop();
    layer.run.get(id)();
  }
  assert.ok(calls.some(c => c.module === 'ExpoDocumentPicker' && c.method === 'getDocumentAsync' && c.args[0].type[0] === 'text/*'));
  tap('שלום %.txt');
  const { assets: [file] } = await picking;
  assert.equal(file.lastModified, 0);
  assert.equal(file.size, 0);
  assert.equal(readFileSync(new URL(file.uri)).length, 0);
  assert.equal(await registry.expoModules.ExponentFileSystem.readAsStringAsync(file.uri), '');
  const pickerImage = registry.expoModules.ExponentImagePicker;
  assert.equal((await pickerImage.requestMediaLibraryPermissionsAsync(false)).accessPrivileges, 'all');
  const legacy = registry.expoModules.ExpoMediaLibrary;
  const next = registry.expoModules.ExpoMediaLibraryNext;
  const pickPhoto = pickerImage.launchImageLibraryAsync({});
  tap('Amber ridge.jpg');
  const photo = (await pickPhoto).assets[0];
  assert.equal(photo.type, 'image');
  assert.deepEqual([photo.width, photo.height], [120, 80]);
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
  const legacyEvents = [];
  const legacyListener = legacy.addListener('mediaLibraryDidChange', event => legacyEvents.push(event));
  await libraryPhoto.setFavorite(true);
  assert.deepEqual(albumEvents.at(-1).updatedAssets, [libraryPhoto.id]);
  assert.deepEqual(legacyEvents, []);
  legacyListener.remove();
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
  const [livePhoto] = (await pair).assets;
  assert.equal(livePhoto.pairedVideoAsset.type, 'pairedVideo');
  assert.equal(livePhoto.pairedVideoAsset.assetId, livePhoto.assetId);
  const [live] = await new next.Query().contains('mediaSubtypes', 'livePhoto').exe();
  assert.match(await live.getLivePhotoVideoUri(), /\.mov$/);
  const liveInfo = await legacy.getAssetInfoAsync(live.id.slice(5));
  assert.equal(liveInfo.pairedVideoAsset.mediaType, 'pairedVideo');
  assert.ok(readFileSync(new URL(liveInfo.pairedVideoAsset.uri)).length > 0);
  const [video] = await new next.Query().within('mediaType', ['video']).eq('duration', 1).exe();
  assert.equal(await video.getDuration(), 1000);
  assert.deepEqual(await new next.Query().within('mediaType', []).exe(), []);
  assert.throws(() => new next.Query().eq('unknown', true), { code: 'ERR_INVALID_QUERY_ARGUMENT' });
  assert.throws(() => new next.Query().eq('mediaType', 'audio/mp3'), { code: 'ERR_INVALID_QUERY_ARGUMENT' });
  assert.throws(() => new next.Query().within('width', [120, false]), { code: 'ERR_INVALID_QUERY_ARGUMENT' });
  assert.throws(() => new next.Query().gt('width', 1.5), { code: 'ERR_INVALID_QUERY_ARGUMENT' });
  assert.deepEqual(await new next.Query().orderBy({ ascending: false }).exeForMetadata(),
    await new next.Query().orderBy({ key: 'modificationTime', ascending: false }).exeForMetadata());
  const [first] = await new next.Query().gte('width', 120).gt('height', 79).lt('height', 81).lte('width', 120)
    .orderBy({ key: 'creationTime', ascending: false }).orderBy('height').offset(0).exe();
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
  assert.deepEqual(await legacy.getAssetsAsync({ album: 'missing' }), await legacy.getAssetsAsync());
  await assert.rejects(legacy.getAssetsAsync({ after: 'missing' }), /cursor/i);
  assert.equal(await legacy.getAssetInfoAsync('missing'), null);
  await assert.rejects(next.Asset.create('file:///outside-the-session.png'), { code: 'ERR_FAILED_TO_CREATE_ASSET' });
  await assert.rejects(legacy.createAssetAsync('file:///outside-the-session.png'), { code: 'ERR_UNREADABLE_ASSET' });
  const audio = join(dataDir, 'Caches', 'voice.mp3');
  writeFileSync(audio, 'audio');
  await assert.rejects(legacy.createAssetAsync(audio), { code: 'ERR_UNSUPPORTED_ASSET_TYPE' });
  await assert.rejects(next.Asset.create(audio), { code: 'ERR_FAILED_TO_CREATE_ASSET', message: /Audio files are not supported/ });
  await assert.rejects(legacy.createAssetAsync(join(dataDir, 'Caches', 'no-extension')), { code: 'ERR_EMPTY_FILE_EXTENSION' });
  registry.simulate('documents', { files: [{ name: 'Index.json', text: '{}' }, { name: 'Untitled', text: '' }] });
  const jsonPick = picker.getDocumentAsync({ type: 'text/*' });
  tap('Index.json');
  assert.equal((await jsonPick).assets[0].mimeType, 'application/json');
  const anyData = picker.getDocumentAsync({ type: 'application/octet-stream' });
  tap('Untitled');
  assert.match((await anyData).assets[0].uri, /\.$/);
  await assert.rejects(pickerImage.launchCameraAsync({}), /permission/i);
  await pickerImage.requestCameraPermissionsAsync();
  const camera = await pickerImage.launchCameraAsync({ mediaTypes: ['videos'] });
  assert.equal(camera.assets[0].assetId, null);
  assert.equal(camera.assets[0].type, 'video');
  const importedMovie = await next.Asset.create(camera.assets[0].uri);
  assert.deepEqual(await importedMovie.getShape(), { width: 120, height: 80 });
  assert.equal(await importedMovie.getDuration(), 1000);
  await importedMovie.delete();
  await assert.rejects(pickerImage.launchImageLibraryAsync({ allowsEditing: true, allowsMultipleSelection: true, videoMaxDuration: 601 }), /600/);
  const overlapping = pickerImage.launchImageLibraryAsync({});
  const previous = rt.alerts.at(-1);
  const replacement = pickerImage.launchImageLibraryAsync({ mediaTypes: ['videos'] });
  assert.ok(!rt.alerts.includes(previous), 'a second launch replaces the active picker context');
  tap('Cancel');
  assert.equal((await replacement).canceled, true);
  assert.equal(await Promise.race([overlapping, Promise.resolve('pending')]), 'pending');
  const nestedName = '北/عام/'.repeat(80) + 'file.docx';
  registry.simulate('documents', { files: [{ name: nestedName, text: 'doc' }] });
  const nested = picker.getDocumentAsync({ type: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document' });
  for (const folder of nestedName.split('/').slice(0, -1)) tap(folder);
  tap('Back'); tap('عام'); tap('file.docx');
  assert.equal((await nested).assets[0].name, 'file.docx');
  // Slider input is synchronous with preview updates; confirmation snapshots the rectangle.
  const editing = pickerImage.launchImageLibraryAsync({ allowsEditing: true, allowsMultipleSelection: true });
  tap('Amber ridge.jpg');
  const editor = rt.alerts.at(-1);
  function descendants(n) { return [n, ...(n.children || (n.child ? [n.child] : [])).flatMap(descendants)]; }
  const inspectCrop = () => descendants(editor.layer.content).find(n => n.id === 'crop-preview').bitmap.crop;
  const adjust = (id, text) => {
    const slider = descendants(editor.layer.content).find(n => n.id === id);
    editor.inputs.get(slider.field)(text);
  };
  assert.deepEqual(inspectCrop(), { x: 20, y: 0, side: 80 });
  adjust('crop-zoom', '80');
  adjust('crop-x', '1e9'); adjust('crop-y', '1e9');
  adjust('crop-y', 'NaN'); adjust('crop-y', ''); adjust('crop-x', 'Infinity');
  assert.deepEqual(inspectCrop(), { x: 119, y: 79, side: 1 });
  adjust('crop-x', '-5'); adjust('crop-y', '0.2'); adjust('crop-zoom', '77');
  assert.deepEqual(inspectCrop(), { x: 0, y: 0, side: 4 });
  rt.request = async (method, params) => {
    assert.equal(method, 'image.encode');
    assert.deepEqual(params.crop, { x: 0, y: 0, side: 4 });
    return { data: '', width: 4, height: 4 };
  };
  tap('Use square crop');
  assert.equal((await editing).assets[0].width, 4);
  const abandoned = pickerImage.launchImageLibraryAsync({ allowsEditing: true });
  tap('Amber ridge.jpg');
  const stale = rt.alerts.at(-1);
  const later = pickerImage.launchImageLibraryAsync({ allowsEditing: true });
  assert.ok(!rt.alerts.includes(stale));
  tap('Blue inlet.png'); tap('Cancel');
  assert.deepEqual(await later, { canceled: true, assets: null });
  assert.equal(await Promise.race([abandoned, Promise.resolve('pending')]), 'pending');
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
  const [permittedPhoto, ...otherPhotos] = await new next.Query().exe();
  assert.deepEqual(otherPhotos, []);
  await assert.rejects(next.Album.getAll(), { code: 'ERR_FAILED_TO_GRANT_PERMISSIONS' });
  await assert.rejects(legacy.getAssetsAsync({ album: 'missing' }), { code: 'E_NO_PERMISSIONS' });
  const cachedPhoto = new URL(await permittedPhoto.getUri());
  assert.ok(readFileSync(cachedPhoto).length > 0);
  const originalPhoto = readFileSync(cachedPhoto);
  writeFileSync(cachedPhoto, 'modified');
  assert.deepEqual(readFileSync(new URL(await permittedPhoto.getUri())), originalPhoto);
  const limitedEvents = [];
  const limitedListener = next.addListener('mediaLibraryDidChange', event => limitedEvents.push(event));
  await permittedPhoto.delete();
  assert.deepEqual(limitedEvents.at(-1).deletedAssets, [permittedPhoto.id]);
  assert.throws(() => readFileSync(cachedPhoto), { code: 'ENOENT' });
  assert.deepEqual(await new next.Query().exe(), []);
  limitedListener.remove();
  registry.simulate('permissions', { mediaLibrary: 'denied', mediaLibraryWriteOnly: 'granted' });
  assert.equal((await next.requestPermissionsAsync()).canAskAgain, false);
  await legacy.saveToLibraryAsync(photo.uri);
  assert.deepEqual((await legacy.getAssetsAsync()).assets, []);
  await legacy.getPermissionsAsync(false);
  await assert.rejects(legacy.getAssetsAsync(), { code: 'ERR_MEDIA_LIBRARY_PERMISSIONS' });
  registry.simulate('permissions', { mediaLibrary: 'granted' });
  const [formerlyAuthorized] = await new next.Query().limit(1).exe();
  const fileToRevoke = new URL(await formerlyAuthorized.getUri());
  registry.simulate('permissions', { mediaLibrary: 'limited' });
  assert.throws(() => readFileSync(fileToRevoke), { code: 'ENOENT' });
  await assert.rejects(formerlyAuthorized.getUri(), { code: 'ERR_ASSET_NOT_FOUND' });
  registry.simulate('permissions', { mediaLibrary: 'granted' });
  registry.simulate('medialibrary', { reset: true });
  const empty = pickerImage.launchImageLibraryAsync({});
  const dismiss = rt.alerts.pop();
  dismiss.run.get(dismiss.layer.dismiss)();
  assert.equal((await empty).canceled, true);
  registry.simulate('medialibrary', { add: [{ filename: 'Tall.png', width: 5, height: 11 }] });
  const portrait = pickerImage.launchImageLibraryAsync({ allowsEditing: true, presentationStyle: 'fullScreen' });
  tap('Tall.png');
  const portraitEditor = rt.alerts.at(-1);
  assert.equal(portraitEditor.layer.kind, 'cover');
  const nodes = () => descendants(portraitEditor.layer.content);
  const portraitRect = () => nodes().find(n => n.id === 'crop-preview').bitmap.crop;
  assert.deepEqual(portraitRect(), { x: 0, y: 3, side: 5 });
  const zoom = nodes().find(n => n.id === 'crop-zoom').field;
  portraitEditor.inputs.get(zoom)('500000');
  assert.deepEqual(portraitRect(), { x: 2, y: 5, side: 1 });
  portraitEditor.inputs.get(zoom)('0');
  assert.deepEqual(portraitRect(), { x: 0, y: 3, side: 5 });
  tap('Cancel');
  assert.equal((await portrait).canceled, true);
  registry.simulate('medialibrary', { reset: true });
  const bulk = Array.from({ length: 1001 }, (_, i) => ({ filename: i + '.jpg', width: 1, height: 1, creationTime: i }));
  registry.simulate('medialibrary', { add: bulk });
  assert.equal((await new next.Query().offset(1000).exe()).length, 1);
  assert.equal((await legacy.getAssetsAsync({ first: 2000 })).assets.length, 1001);
  const many = pickerImage.launchImageLibraryAsync({ allowsMultipleSelection: true, orderedSelection: true, selectionLimit: 0 });
  const largeLayer = rt.alerts.at(-1);
  const buttons = descendants(largeLayer.layer.content).filter(n => n.kind === 'button');
  assert.equal(buttons.length, 1003);
  const originalIds = ['1000.jpg', '0.jpg'].map(label => buttons.find(n => n.label.text === label).action);
  for (const id of originalIds) {
    assert.equal(rt.alerts.at(-1), largeLayer);
    largeLayer.run.get(id)();
  }
  tap('Done');
  assert.deepEqual((await many).assets.map(a => a.fileName), ['1000.jpg', '0.jpg']);
} finally { rmSync(dataDir, { recursive: true, force: true }); }
