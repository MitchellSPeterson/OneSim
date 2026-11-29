// Session-owned picker files. The same storage implementation runs in the browser worker's virtual fs.
'use strict';
const fs = require('node:fs');
const path = require('node:path');
const { randomUUID } = require('node:crypto');
const { Buffer } = require('node:buffer');
const { pathToFileURL, fileURLToPath } = require('node:url');

const imageInfo = require('./image-info.js');
const editSquare = require('./media-crop.js');
const movieMetadata = require('./media-metadata.js');
const mediaTypeForExtension = require('./media-types.js');
const mimeOf = name => mediaTypeForExtension(path.extname(name).slice(1)) || 'application/octet-stream';
const error = (code, message) => Object.assign(new Error(message), { code });

module.exports = function createMedia(rt, h, perms, notify) {
  const root = path.resolve(h.cfg.dataDir);
  const index = path.join(root, 'media.json');
  let state;
  let action = 0x100000000;
  let documentOpen = false;
  let legacyWriteOnly = false;
  const uri = p => pathToFileURL(p).href;
  function write(folder, name, bytes) {
    const dir = path.join(root, folder);
    fs.mkdirSync(dir, { recursive: true });
    const dest = path.join(dir, name);
    fs.writeFileSync(dest, bytes);
    return dest;
  }
  function input(spec, media = false) {
    const original = spec.path?.startsWith('file:') ? fileURLToPath(spec.path) : spec.path;
    const name = path.basename(spec.filename || spec.name || original || 'Untitled');
    if (!name || name === '.' || name === '..') throw error('ERR_INVALID_ARGUMENT', 'A file name is required');
    const bytes = original ? fs.readFileSync(original) : spec.base64 != null ? Buffer.from(spec.base64, 'base64') : Buffer.from(spec.text ?? '');
    const id = randomUUID();
    const file = write('Media/' + id, name, bytes);
    const modified = spec.modified ?? (original ? fs.statSync(original).mtimeMs : Date.now());
    const item = { id, name, file, size: bytes.length, mimeType: spec.mimeType || mimeOf(name), modified };
    if (!media) {
      const folder = path.dirname('/' + (spec.name || name));
      return { ...item, folder: path.normalize(folder) };
    }
    const dims = item.mimeType.startsWith('image/') ? imageInfo(bytes) : movieMetadata(bytes);
    return { ...item, id: id + '/L0/001', width: spec.width ?? dims?.width ?? 0, height: spec.height ?? dims?.height ?? 0,
      creationTime: spec.creationTime ?? modified, modificationTime: spec.modificationTime ?? modified,
      duration: spec.duration ?? dims?.duration ?? 0, mediaSubtypes: spec.subtypes || [], isFavorite: !!spec.favorite,
      exif: spec.exif || {}, location: spec.location ?? null, orientation: spec.orientation ?? 1,
      paired: spec.pairedVideo ? input(spec.pairedVideo, true) : null };
  }
  function save() { fs.writeFileSync(index + '.tmp', JSON.stringify(state)); fs.renameSync(index + '.tmp', index); }
  function library() {
    if (!state) {
      if (fs.existsSync(index)) state = JSON.parse(fs.readFileSync(index, 'utf8'));
      else {
        const seeds = require('./media-seeds.js');
        state = { assets: seeds.photos.map(x => input(x, true)), documents: seeds.documents.map(x => input(x)), albums: [], limited: [] };
        save();
      }
    }
    return state;
  }
  function present({ title, items, kind = 'media', enabled = () => true, multiple, limit = 0, selected = [], ordered, cover, finish, cancel }) {
    return new Promise((resolve, reject) => {
      let folder = '/';
      const chosen = new Set(selected);
      const byId = new Map(items.map(item => [item.id, item]));
      const ids = new Map();
      const entry = { kind, retain: true, run: new Map(), layer: null };
      function close() {
        const index = rt.alerts.indexOf(entry);
        if (index >= 0) rt.alerts.splice(index, 1);
        rt.scheduleEmit();
      }
      function draw() {
        const run = new Map();
        function button(key, text, fn, disabled = false) {
          if (!ids.has(key)) ids.set(key, ++action);
          const id = ids.get(key);
          if (!disabled) run.set(id, fn);
          return { kind: 'button', id: 'media-' + id, action: id, disabled, label: { kind: 'text', id: 'label-' + id, text } };
        }
        function complete() {
          close();
          const result = ordered ? [...chosen].map(id => byId.get(id)).filter(Boolean) : items.filter(item => chosen.has(item.id));
          try { resolve(finish(result)); } catch (e) { reject(e); }
        }
        const numbers = new Map([...chosen].map((id, i) => [id, i + 1]));
        const folders = new Set();
        const prefix = folder === '/' ? '/' : folder + '/';
        const files = items.filter(item => {
          if (!item.folder || item.folder === folder) return true;
          if (item.folder.startsWith(prefix)) folders.add(item.folder.slice(prefix.length).split('/')[0]);
          return false;
        });
        const rows = files.map(item => {
          const active = chosen.has(item.id);
          const label = active ? (ordered ? numbers.get(item.id) + '. ' : '✓ ') + item.name : item.name;
          const select = button('item:' + item.id, label, () => {
            if (active) chosen.delete(item.id); else chosen.add(item.id);
            if (multiple) draw(); else complete();
          }, !enabled(item) || (!active && limit > 0 && chosen.size >= limit));
          if (!item.mimeType?.startsWith('image/') || !item.width || !item.height) return select;
          const preview = { kind: 'image', id: 'thumb-' + item.id, resizable: true, contentMode: 'fit',
            bitmap: { path: item.file, width: item.width, height: item.height, scale: 1 }, modifiers: [{ frame: { width: 80, height: 54 } }] };
          return { kind: 'hstack', id: 'row-' + item.id, spacing: 14, children: [preview, select] };
        });
        const open = subfolder => { folder = subfolder; draw(); };
        const links = [...folders].sort().map(name => button('folder:' + path.join(folder, name), name, () => open(path.join(folder, name))));
        if (folder !== '/') links.unshift(button('back', 'Back', () => open(path.dirname(folder))));
        const cancelButton = button('cancel', 'Cancel', () => { close(); resolve(cancel()); });
        const stack = (id, children) => ({ kind: 'vstack', id, spacing: 14, children });
        const heading = { kind: 'text', id: 'media-title', text: folder === '/' ? title : path.basename(folder), modifiers: [{ font: { style: 'title2', weight: 'bold' } }] };
        const children = [heading];
        children.push({ kind: 'scroll', id: 'media-scroll', axis: 'vertical', child: stack('media-rows', links.concat(rows)) });
        if (multiple) children.push(button('done', 'Done', complete, !chosen.size && !selected.length));
        children.push(cancelButton);
        const content = stack('media-picker', children);
        entry.run = run;
        entry.layer = cover ? { kind: 'cover', content } : { kind: 'sheet', dismiss: cancelButton.action, dragIndicator: true, content };
        rt.scheduleEmit();
      }
      rt.alerts.push(entry);
      draw();
    });
  }
  function accessibleUri(item) {
    // Hand the caller a readable file in its own sandbox only after Photo Library authorizes the asset.
    return uri(write('Caches/MediaLibrary/' + item.id, item.name, fs.readFileSync(item.file)));
  }
  function clearCopies(asset) {
    for (let item = asset; item; item = item.paired) {
      fs.rmSync(path.join(root, 'Caches', 'MediaLibrary', item.id), { recursive: true, force: true });
    }
  }
  function copy(item, folder) {
    const name = randomUUID() + (path.extname(item.name) || '.');
    return uri(write(folder, name, fs.readFileSync(item.file)));
  }
  function inboxCopy(item) {
    const client = rt.manifest?.extra?.expoClient;
    const bundle = client?.ios?.bundleIdentifier;
    const folder = 'tmp/' + (/^[a-z0-9.-]+$/i.test(bundle || '') ? bundle : 'host.exp.Exponent') + '-Inbox';
    const ext = path.extname(item.name);
    let name = item.name;
    for (let i = 2; fs.existsSync(path.join(root, folder, name)); i++) name = path.basename(item.name, ext) + ' ' + i + ext;
    return uri(write(folder, name, fs.readFileSync(item.file)));
  }
  const documents = {
    async getDocumentAsync(options = {}) {
      if (documentOpen) throw error('ERR_PICKING_IN_PROGRESS', 'Different document picking in progress. Await other document picking first');
      const filters = [].concat(options.type ?? '*/*');
      documentOpen = true;
      try {
        return await present({ title: 'OneSim documents', items: library().documents, multiple: options.multiple,
          enabled: f => filters.some(t => t === '*/*' || t === 'application/octet-stream' || t === f.mimeType ||
            (t.endsWith('/*') && f.mimeType.startsWith(t.slice(0, -1))) ||
            (t === 'text/*' && /(?:\/|\+)(?:json|xml)$/.test(f.mimeType))),
          cancel: () => ({ canceled: true, assets: null }), finish: files => ({ canceled: false, assets: files.map(f => ({
            uri: options.copyToCacheDirectory === false ? inboxCopy(f) : copy(f, 'Caches/DocumentPicker'),
            name: f.name, size: f.size, mimeType: f.mimeType, lastModified: Math.trunc(f.modified),
          })) }) });
      } finally { documentOpen = false; }
    },
  };
  const permissionKeys = ['camera', 'mediaLibrary', 'mediaLibraryWriteOnly'];
  if (fs.existsSync(index)) Object.assign(perms, library().permissions);
  function setPermission(key, value, replay = false) {
    if (!permissionKeys.includes(key)) return false;
    const db = library();
    if (replay && db.permissions && key in db.permissions) return true;
    const prior = key === 'mediaLibrary' ? visible() : [];
    perms[key] = value;
    db.permissions = { ...db.permissions, [key]: value };
    save();
    if (prior.length) revokeCopies(prior);
    return true;
  }
  function permission(writeOnly, ask = false, camera = false) {
    const key = camera ? 'camera' : writeOnly ? 'mediaLibraryWriteOnly' : 'mediaLibrary';
    const implied = writeOnly && ['granted', 'limited'].includes(perms.mediaLibrary);
    if (ask && !implied && perms[key] === 'undetermined') setPermission(key, 'granted');
    const value = implied ? 'granted' : perms[key];
    const granted = ['limited', 'granted'].includes(value);
    return { status: granted ? 'granted' : value, expires: 'never', granted, canAskAgain: value !== 'denied',
      ...(!camera && { accessPrivileges: value === 'limited' ? 'limited' : granted ? 'all' : 'none' }) };
  }
  function requireNextAccess(writeOnly = false, full = false) {
    const p = permission(writeOnly);
    if (!p.granted || (full && p.accessPrivileges !== 'all')) throw error('ERR_FAILED_TO_GRANT_PERMISSIONS', 'Unable to grant permissions');
  }
  function requireLegacyAccess(full = false) {
    if (full) {
      if (permission(false).accessPrivileges !== 'all') {
        throw error('E_NO_PERMISSIONS', 'MEDIA_LIBRARY permission is required to do this operation.');
      }
    } else if (!permission(legacyWriteOnly).granted) {
      throw error('ERR_MEDIA_LIBRARY_PERMISSIONS', 'Media Library permission is required to do this operation');
    }
  }
  const visible = () => library().assets.filter(a => perms.mediaLibrary === 'granted' || (perms.mediaLibrary === 'limited' && state.limited.includes(a.id)));
  function revokeCopies(prior) {
    const allowed = new Set(visible().map(a => a.id));
    for (const asset of prior) if (!allowed.has(asset.id)) clearCopies(asset);
  }
  const find = id => visible().find(a => a.id === String(id).replace(/^ph:\/\//, ''));
  function resolve(id) {
    const a = find(id);
    if (!a) throw error('ERR_ASSET_NOT_FOUND', 'Asset not found: ' + id);
    return a.file;
  }
  function mediaType(a) { return a.mimeType.split('/')[0]; }
  function legacyAsset(a) {
    return { id: a.id, filename: a.name, uri: 'ph://' + a.id, mediaType: mediaType(a) === 'image' ? 'photo' : mediaType(a),
      pairedVideoAsset: null, ...(a.location && { location: a.location }), mediaSubtypes: a.mediaSubtypes, width: a.width, height: a.height, creationTime: a.creationTime, modificationTime: a.modificationTime, duration: a.duration };
  }
  function change(inserted = [], deleted = [], updated = [], previousAccess = state.limited) {
    const deletedIds = new Set(deleted.map(a => a.id));
    if (deletedIds.size) state.limited = state.limited.filter(id => !deletedIds.has(id));
    save();
    const pending = [...deleted];
    while (pending.length) {
      const asset = pending.pop();
      if (asset.paired) pending.push(asset.paired);
      try {
        fs.rmSync(path.dirname(asset.file), { recursive: true, force: true });
        fs.rmSync(path.join(root, 'Caches', 'MediaLibrary', asset.id), { recursive: true, force: true });
      } catch (cause) {
        h.log('OneSim: unable to remove deleted media files: ' + cause.message);
      }
    }
    const permitted = (a, ids) => perms.mediaLibrary === 'granted' || (perms.mediaLibrary === 'limited' && ids.includes(a.id));
    const visibleInserted = inserted.filter(a => permitted(a, state.limited));
    const visibleDeleted = deleted.filter(a => permitted(a, previousAccess));
    const visibleUpdated = updated.filter(a => permitted(a, state.limited));
    for (const [module, map] of [['ExpoMediaLibrary', legacyAsset], ['ExpoMediaLibraryNext', a => 'ph://' + a.id]]) {
      if (!visibleInserted.length && !visibleDeleted.length && (module === 'ExpoMediaLibrary' || !visibleUpdated.length)) continue;
      notify(module, 'mediaLibraryDidChange', { hasIncrementalChanges: true,
        insertedAssets: visibleInserted.map(map), deletedAssets: visibleDeleted.map(map), updatedAssets: visibleUpdated.map(map) });
    }
  }
  function setFavorite(asset, value) {
    asset.isFavorite = value;
    asset.modificationTime = Date.now();
    change([], [], [asset]);
  }
  const permissions = { getPermissionsAsync: async w => permission(w), requestPermissionsAsync: async w => permission(w, true) };
  function limited() {
    if (perms.mediaLibrary !== 'limited') return;
    return present({ title: 'OneSim library access', items: library().assets, multiple: true, selected: state.limited,
      finish: items => {
        const prior = visible();
        state.limited = items.map(a => a.id);
        save(); revokeCopies(prior);
        for (const m of ['ExpoMediaLibrary','ExpoMediaLibraryNext']) notify(m, 'mediaLibraryDidChange', { hasIncrementalChanges: false });
      },
      cancel: () => undefined });
  }
  const images = {
    getMediaLibraryPermissionsAsync: permissions.getPermissionsAsync, requestMediaLibraryPermissionsAsync: permissions.requestPermissionsAsync,
    getCameraPermissionsAsync: async () => permission(false, false, true), requestCameraPermissionsAsync: async () => permission(false, true, true),
    async launchCameraAsync(o = {}) {
      if (!permission(false, false, true).granted) throw error('ERR_MISSING_CAMERA_PERMISSION', 'Missing camera or camera roll permission');
      if (o.allowsEditing && o.videoMaxDuration > 600) throw error('ERR_MAX_DURATION_WHILE_EDITING_EXCEEDED', "'videoMaxDuration' limits to 600 when 'allowsEditing=true'");
      const wanted = [].concat(o.mediaTypes || ['images']);
      const seeds = require('./media-seeds.js').photos;
      const source = library().camera || seeds.find(a => mimeOf(a.filename).startsWith(wanted.includes('videos') && !wanted.includes('images') ? 'video/' : 'image/'));
      return { canceled: false, assets: [await pickAsset(input(source, true), o, true)] };
    },
    async launchImageLibraryAsync(o = {}) {
      if (o.allowsEditing && o.videoMaxDuration > 600) throw error('ERR_MAX_DURATION_WHILE_EDITING_EXCEEDED', "'videoMaxDuration' limits to 600 when 'allowsEditing=true'");
      const types = [].concat(o.mediaTypes || []);
      const items = library().assets.filter(a => mediaType(a) === 'video' ? types.includes('videos') :
        mediaType(a) === 'image' && (!types.length || types.includes('images') || (types.includes('livePhotos') && a.paired)));
      const previous = rt.alerts.findIndex(a => a.kind === 'imagePicker');
      if (previous >= 0) rt.alerts.splice(previous, 1);
      const multiple = o.allowsMultipleSelection && !o.allowsEditing;
      const cover = /^(fullScreen|overFullScreen|currentContext|overCurrentContext)$/.test(o.presentationStyle);
      return present({ kind: 'imagePicker', title: 'OneSim media', items, multiple, ordered: o.orderedSelection,
        limit: multiple ? o.selectionLimit : 1, cover,
        finish: async selected => {
          if (o.allowsEditing && mediaType(selected[0]) === 'image') {
            return editSquare(rt, selected[0], () => ++action, crop => pickAsset(selected[0], o, false, crop), cover);
          }
          return { canceled: false, assets: await Promise.all(selected.map(a => pickAsset(a, o))) };
        },
        cancel: () => ({ canceled: true, assets: null }) });
    },
  };
  async function pickAsset(a, o, camera = false, selectedCrop) {
    const type = mediaType(a);
    const paired = !o.allowsEditing && a.paired && [].concat(o.mediaTypes || []).includes('livePhotos');
    let { width, height, size, name, mimeType } = a;
    let output;
    let base64 = null;
    if (type === 'image') {
      const crop = selectedCrop ?? !!o.allowsEditing;
      const quality = Math.max(0, Math.min(1, o.quality ?? 1));
      const format = mimeType === 'image/jpeg' ? 'jpeg' : 'png';
      const encode = format => rt.request('image.encode', { data: fs.readFileSync(a.file).toString('base64'), format, crop, quality });
      if (crop || (format === 'jpeg' && quality < 1)) {
        const encoded = await encode(format);
        const bytes = Buffer.from(encoded.data, 'base64');
        const ext = format === 'jpeg' ? '.jpg' : '.png';
        name = path.basename(name, path.extname(name)) + ext;
        mimeType = 'image/' + format;
        width = encoded.width; height = encoded.height; size = bytes.length;
        output = uri(write('Caches/ImagePicker', randomUUID() + ext, bytes));
        if (o.base64 && format === 'jpeg') base64 = encoded.data;
      }
      if (o.base64 && !base64) {
        if (paired || (!crop && format === 'jpeg' && quality === 1)) base64 = fs.readFileSync(a.file).toString('base64');
        else base64 = (await encode('jpeg')).data;
      }
    }
    return { assetId: camera ? null : a.id, type: paired ? 'livePhoto' : type, uri: output || copy(a, 'Caches/ImagePicker'),
      width, height, fileName: name, fileSize: size, mimeType,
      duration: type === 'video' ? a.duration * 1000 : null, exif: o.exif && type === 'image' ? a.exif : null,
      base64,
      pairedVideoAsset: paired ? { ...(await pickAsset(a.paired, o)), assetId: a.id, type: 'pairedVideo' } : null };
  }
  function imported(location, next = false) {
    const p = path.resolve(location.startsWith('file:') ? fileURLToPath(location) : location);
    const name = path.basename(p);
    const mime = mimeOf(p);
    const kind = mime.split('/')[0];
    const fail = (code, legacyReason, nextReason) => {
      throw next ? error('ERR_FAILED_TO_CREATE_ASSET', 'Unable to create an asset ' + nextReason) : error(code, legacyReason);
    };
    if (path.extname(p).length <= 1) fail('ERR_EMPTY_FILE_EXTENSION', "Could not get the file's extension - it was empty.", "File '" + name + "' has no extension");
    if (!['image', 'video'].includes(kind)) {
      const reason = kind === 'audio' ? 'Audio files are not supported: ' + name : "File '" + name + "' has an unknown media type";
      fail('ERR_UNSUPPORTED_ASSET_TYPE', 'This URL does not contain a valid asset type: ' + uri(p), reason);
    }
    const requestFailure = 'Unable to create ' + kind + ' asset request for ' + name;
    if (!['Documents', 'Caches', 'Bundle', 'tmp'].some(dir => p.startsWith(path.join(root, dir) + path.sep)) ||
        !fs.existsSync(p) || !fs.statSync(p).isFile()) {
      fail('ERR_UNREADABLE_ASSET', "File " + uri(p) + " isn't readable", requestFailure);
    }
    const a = input({ path: p }, true);
    if (!a.size || (['image/jpeg', 'image/png', 'image/gif', 'image/webp', 'video/mp4', 'video/quicktime'].includes(a.mimeType) && !a.width)) {
      fs.rmSync(path.dirname(a.file), { recursive: true, force: true });
      fail('ERR_SAVE_ASSET', "Asset couldn't be saved to photo library: unspecified error", requestFailure);
    }
    return a;
  }
  function resetRemove(ids) {
    const removed = library().assets.filter(a => ids.has(a.id));
    state.assets = state.assets.filter(a => !ids.has(a.id));
    for (const album of state.albums) album.ids = album.ids.filter(id => !ids.has(id));
    return removed;
  }
  const albums = () => [...library().albums, ...[['Library', () => true], ['Favorites', a => a.isFavorite], ['Videos', a => mediaType(a) === 'video']].map(([title, test]) =>
    ({ id: 'smart-' + title, title, type: 'smartAlbum', ids: visible().filter(test).map(a => a.id) }))];
  function albumBy(id, editable = false) {
    const album = albums().find(a => a.id === id || a.id.split('/')[0] === id);
    if (!album) throw error('ERR_ALBUM_NOT_FOUND', 'Album not found: ' + id);
    if (editable && album.type === 'smartAlbum') throw error('ERR_UNSUPPORTED_ALBUM_TYPE', 'Unsupported album collection type: smartAlbum');
    return album;
  }
  const albumInfo = a => ({ id: a.id.split('/')[0], title: a.title, type: a.type, assetCount: a.ids.length, folderName: null, startTime: null, endTime: null, approximateLocation: null, locationNames: [] });
  function insert(a, album) {
    library().assets.unshift(a);
    if (album) album.ids.push(a.id);
    if (perms.mediaLibrary === 'limited') state.limited.push(a.id);
  }
  function sorted(items, descriptors) {
    return items.sort((a, b) => {
      for (const {key, ascending} of descriptors) {
        const cmp = a[key] < b[key] ? -1 : a[key] > b[key] ? 1 : 0;
        if (cmp) return ascending ? cmp : -cmp;
      }
      return 0;
    });
  }
  const values = list => Object.fromEntries(list.map(k => [k, k]));
  const legacyConstants = {
    CHANGE_LISTENER_NAME: 'mediaLibraryDidChange',
    MediaType: values(['all','photo','video','audio','unknown']), SortBy: values(['default','creationTime','modificationTime','duration','mediaType','width','height']),
  };
  const legacy = {
    async getPermissionsAsync(writeOnly = false) { legacyWriteOnly = writeOnly; return permission(writeOnly); },
    async requestPermissionsAsync(writeOnly = false) { legacyWriteOnly = writeOnly; return permission(writeOnly, true); },
    presentPermissionsPickerAsync: async () => limited(),
    async createAssetAsync(location, albumId) {
      requireLegacyAccess(); const album = albumId && albumBy(albumId, true);
      const a = imported(location); insert(a, album); change([a]); return legacyAsset(a);
    },
    async saveToLibraryAsync(location) {
      if (!permission(true, true).granted) throw error('ERR_MEDIA_LIBRARY_PERMISSIONS', 'Media Library permission is required to do this operation');
      const asset = imported(location); insert(asset); change([asset]);
    },
    async getAssetInfoAsync(id) {
      requireLegacyAccess(); const a = find(id);
      if (!a) return null;
      return { ...legacyAsset(a), localUri: accessibleUri(a), location: a.location, exif: a.exif, isFavorite: a.isFavorite,
        isNetworkAsset: false, isHidden: false, orientation: a.orientation,
        pairedVideoAsset: a.paired ? { ...legacyAsset(a.paired), uri: accessibleUri(a.paired), mediaType: 'pairedVideo',
          creationTime: a.creationTime, modificationTime: a.modificationTime } : null };
    },
    async getAssetsAsync(o = {}) {
      requireLegacyAccess();
      if (o.album) requireLegacyAccess(true);
      const album = o.album && albums().find(a => a.id === o.album || a.id.split('/')[0] === o.album);
      const items = visible().filter(a => !album || album.ids.includes(a.id)).map(legacyAsset).filter(a =>
        (!o.mediaType?.length || o.mediaType.includes('all') || o.mediaType.includes(a.mediaType)) &&
        (!o.mediaSubtypes?.length || o.mediaSubtypes.some(s => a.mediaSubtypes.includes(s))) &&
        (o.createdAfter == null || a.creationTime > o.createdAfter) && (o.createdBefore == null || a.creationTime < o.createdBefore));
      sorted(items, (o.sortBy || []).map(s => { const [key, dir] = s.split(' '); return { key, ascending: dir === 'ASC' }; }));
      if (o.after && !find(o.after)) throw error('ERR_CURSOR', "Couldn't find cursor");
      const start = o.after ? items.findIndex(a => a.id === o.after) + 1 : 0;
      const assets = items.slice(start, start + (o.first ?? 20));
      return { assets, endCursor: assets.at(-1)?.id ?? o.after ?? null, totalCount: items.length, hasNextPage: start + assets.length < items.length };
    },
    async setAssetFavoriteAsync(id, favorite) {
      requireLegacyAccess(); const a = find(id); if (!a) return false;
      setFavorite(a, favorite); return true;
    },
    async deleteAssetsAsync(ids) {
      requireLegacyAccess(); const removed = resetRemove(new Set(ids.map(id => find(id)?.id).filter(Boolean))); change([], removed); return true;
    },
    async getAlbumsAsync(o = {}) { requireLegacyAccess(true); return (o.includeSmartAlbums ? albums() : library().albums).map(albumInfo); },
    async getAlbumAsync(title) { requireLegacyAccess(true); const a = library().albums.find(a => a.title === title); return a ? albumInfo(a) : null; },
    async getMomentsAsync() { requireLegacyAccess(); return []; },
    async createAlbumAsync(title, assetId, location) {
      requireLegacyAccess(true);
      const refs = location ? [location] : assetId ? [new Asset('ph://' + assetId)] : [];
      return albumInfo(albumBy((await Album.create(title, refs)).id));
    },
    async addAssetsToAlbumAsync(ids, album) { requireLegacyAccess(true); await new Album(album).add(ids.map(id => new Asset('ph://' + id))); return true; },
    async removeAssetsFromAlbumAsync(ids, album) { requireLegacyAccess(true); await new Album(album).removeAssets(ids.map(id => new Asset('ph://' + id))); return true; },
    async deleteAlbumsAsync(ids, remove) { requireLegacyAccess(true); await Album.delete(ids.map(id => new Album(id)), remove); return true; },
  };
  function metadata(a) {
    return { id: 'ph://' + a.id, filename: a.name, mediaType: mediaType(a), mediaSubtypes: a.mediaSubtypes,
      width: a.width, height: a.height, creationTime: a.creationTime, modificationTime: a.modificationTime,
      duration: a.duration ? Math.trunc(a.duration * 1000) : null, isFavorite: a.isFavorite };
  }
  class Asset extends h.expo.SharedObject {
    constructor(id) { super(); this.id = id; }
    record() {
      const a = find(this.id);
      if (!a) throw error('ERR_ASSET_NOT_FOUND', 'Asset not found: ' + this.id);
      return a;
    }
    async getInfo() { const a = this.record(); return { ...metadata(a), uri: accessibleUri(a) }; }
    async getUri() { return accessibleUri(this.record()); }
    async getShape() { const { width, height } = this.record(); return width && height ? { width, height } : null; }
    async getLivePhotoVideoUri() { const a = this.record(); return a.paired ? accessibleUri(a.paired) : null; }
    async getIsInCloud() { this.record(); return false; }
    async getAlbums() { const a = this.record(); return library().albums.filter(b => b.ids.includes(a.id)).map(b => new Album(b.id)); }
    async setFavorite(value) { setFavorite(this.record(), value); }
    async delete() { await Asset.delete([this]); }
    static async create(location, album) {
      requireNextAccess(true);
      const collection = album && albumBy(album.id, true);
      const asset = imported(location, true); insert(asset, collection); change([asset]);
      return new Asset('ph://' + asset.id);
    }
    static async delete(assets) {
      requireNextAccess();
      const removed = resetRemove(new Set(assets.map(a => find(a.id)?.id).filter(Boolean)));
      change([], removed);
    }
  }
  const getters = { getCreationTime: 'creationTime', getModificationTime: 'modificationTime', getExif: 'exif', getMediaSubtypes: 'mediaSubtypes',
    getFilename: 'name', getLocation: 'location', getWidth: 'width', getHeight: 'height', getFavorite: 'isFavorite' };
  for (const [name, field] of Object.entries(getters)) Asset.prototype[name] = async function() { return this.record()[field]; };
  Asset.prototype.getOrientation = async function() { const a = this.record(); return mediaType(a) === 'image' ? a.orientation : null; };
  Asset.prototype.getMediaType = async function() { return mediaType(this.record()); };
  Asset.prototype.getDuration = async function() { return metadata(this.record()).duration; };
  class Album extends h.expo.SharedObject {
    constructor(id) { super(); this.id = id; }
    record(edit = false) { requireNextAccess(false, true); return albumBy(this.id, edit); }
    async getTitle() { return this.record().title; }
    async getAssets() { return this.record().ids.map(id => new Asset('ph://' + id)); }
    async getAssetCount() { return this.record().ids.length; }
    async getType() { return this.record().type; }
    async add(refs) { const b = this.record(true); b.ids = [...new Set([...b.ids, ...refs.map(a => a.record().id)])]; save(); }
    async removeAssets(refs) { const b = this.record(true); const ids = new Set(refs.map(a => a.record().id)); b.ids = b.ids.filter(id => !ids.has(id)); save(); }
    async delete() { await Album.delete([this]); }
    static async getAll() { requireNextAccess(false, true); return library().albums.map(b => new Album(b.id)); }
    static async getSmartAlbums() { requireNextAccess(false, true); return albums().filter(a => a.type === 'smartAlbum').map(b => new Album(b.id)); }
    static async getAlbumsMetadata() { requireNextAccess(false, true); return library().albums.map(({ id, title, type }) => ({ id, title, type })); }
    static async get(title) { requireNextAccess(false, true); const a = library().albums.find(a => a.title === title); return a ? new Album(a.id) : null; }
    static async create(title, refs = []) {
      requireNextAccess(false, true); const added = [];
      const ids = refs.map(ref => {
        if (typeof ref !== 'string') return ref.record().id;
        const a = imported(ref, true); added.push(a); return a.id;
      });
      const b = { id: randomUUID() + '/L0/040', title, ids: [...new Set(ids)], type: 'album' };
      library().albums.push(b); for (const a of added) insert(a);
      change(added); return new Album(b.id);
    }
    static async delete(refs, remove = false) {
      requireNextAccess(false, true);
      const doomed = refs.map(b => b.record(true));
      state.albums = state.albums.filter(b => !doomed.includes(b));
      const removed = remove ? resetRemove(new Set(doomed.flatMap(b => b.ids))) : [];
      change([], removed);
    }
  }
  const queryFields = new Set(['creationTime', 'modificationTime', 'mediaType', 'width', 'height', 'duration', 'isFavorite', 'mediaSubtypes']);
  const queryMediaTypes = new Set(['image', 'video', 'audio', 'unknown']);
  const querySubtypes = new Set(['depthEffect', 'hdr', 'highFrameRate', 'livePhoto', 'panorama', 'screenshot', 'stream', 'timelapse', 'spatialMedia', 'videoCinematic']);
  function queryField(key) {
    if (!queryFields.has(key)) throw error('ERR_INVALID_QUERY_ARGUMENT', 'Invalid query field: ' + key);
    return key;
  }
  function queryValue(value, valid) {
    if (!valid(value)) throw error('ERR_INVALID_QUERY_ARGUMENT', 'Invalid query value: ' + value);
    return value;
  }
  const comparable = value => Number.isInteger(value) || typeof value === 'boolean' || queryMediaTypes.has(value);
  class Query extends h.expo.SharedObject {
    constructor() { super(); this.filters = []; this.sorts = []; this.start = 0; this.count = Infinity; }
    eq(k, v) { queryField(k); queryValue(v, comparable); this.filters.push(a => a[k] === v); return this; }
    within(k, vs) {
      queryField(k);
      queryValue(vs, value => Array.isArray(value) && value.every(comparable) && value.every(v => typeof v === typeof value[0]));
      // SDK 58's array date predicate accepts seconds, while its single-date predicates accept milliseconds.
      const values = new Set((k === 'creationTime' || k === 'modificationTime') ? vs.map(v => v * 1000) : vs);
      this.filters.push(a => values.has(a[k])); return this;
    }
    contains(k, v) {
      queryField(k); queryValue(v, value => querySubtypes.has(value));
      this.filters.push(a => Array.isArray(a[k]) && a[k].includes(v)); return this;
    }
    compare(k, v, op) {
      queryField(k); queryValue(v, Number.isInteger);
      this.filters.push(a => op(a[k], v)); return this;
    }
    gt(k, v) { return this.compare(k, v, (a, b) => a > b); }
    gte(k, v) { return this.compare(k, v, (a, b) => a >= b); }
    lt(k, v) { return this.compare(k, v, (a, b) => a < b); }
    lte(k, v) { return this.compare(k, v, (a, b) => a <= b); }
    limit(v) { this.count = this.bound('limit', v); return this; }
    offset(v) { this.start = this.bound('offset', v); return this; }
    bound(name, v) { if (!Number.isInteger(v) || v < 0) throw error('ERR_INVALID_QUERY_ARGUMENT', 'Invalid query argument: ' + name + ' must be greater than or equal to 0'); return v; }
    orderBy(s) {
      this.sorts.push(typeof s === 'string' ? { key: queryField(s), ascending: true } :
        { key: queryField(s.key ?? 'modificationTime'), ascending: s.ascending ?? true }); return this;
    }
    album(a) { this.collection = a; return this; }
    async exeForMetadata() {
      const ids = this.collection && new Set(this.collection.record().ids);
      const rows = visible().filter(a => !ids || ids.has(a.id)).map(metadata).filter(a => {
        // PhotoKit compares durations in seconds, including zero for stills. The metadata record returns milliseconds.
        const candidate = { ...a, duration: (a.duration || 0) / 1000 };
        return this.filters.every(f => f(candidate));
      });
      return sorted(rows, this.sorts).slice(this.start, this.start + this.count);
    }
    async exe() { return (await this.exeForMetadata()).map(a => new Asset(a.id)); }
  }
  const next = { ...permissions, presentPermissionsPicker: async () => limited() };

  const simulators = {
    imagepicker(s, replay) { if (!replay) { library().camera = s.camera; save(); } },
    medialibrary(s, replay) {
      if (replay) return;
      const db = library();
      const previousAccess = db.limited;
      const prior = s.limited ? visible() : [];
      const added = (s.add || []).map(x => input(x, true));
      const removed = resetRemove(new Set(s.reset ? db.assets.map(a => a.id) : s.remove || []));
      if (s.reset) db.albums = [];
      db.assets = added.concat(db.assets);
      if (s.limited) db.limited = s.limited.map(id => id.replace(/^ph:\/\//, ''));
      change(added, removed, [], previousAccess);
      if (prior.length) revokeCopies(prior);
    },
    documents(s, replay) { if (!replay) { library().documents = (s.files || []).map(x => input(x)); save(); } },
  };
  return { documents, images, legacy, legacyConstants, next, classes: { Asset, Album, Query }, resolve, simulators, setPermission };
};
