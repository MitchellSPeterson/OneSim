'use strict';

const fs = require('node:fs');
const path = require('node:path');
const { URL, pathToFileURL } = require('node:url');
const { randomUUID } = require('node:crypto');

const extensions = new Map(Object.entries({
  'public.plain-text': 'txt', 'text/plain': 'txt', 'public.jpeg': 'jpg', 'image/jpeg': 'jpg',
  'public.png': 'png', 'image/png': 'png', 'com.adobe.pdf': 'pdf', 'application/pdf': 'pdf',
  'public.json': 'json', 'application/json': 'json', 'public.mpeg-4': 'mp4', 'video/mp4': 'mp4',
  'public.html': 'html', 'text/html': 'html', 'application/zip': 'zip', 'public.zip-archive': 'zip',
}));

module.exports = function sharing(rt, cfg, files, nfetch, show) {
  const store = path.join(cfg.dataDir, 'sharing.json');
  const cache = files.legacyConstants.cacheDirectory + 'expo-sharing-tmp/';
  const inbox = files.legacyConstants.cacheDirectory + 'expo-sharing-inbox/';
  const session = randomUUID();
  const completed = [];
  let initialized = false;
  function group() {
    const plugins = rt.manifest?.extra?.expoClient?.plugins || [];
    const ios = rt.manifest?.extra?.expoClient?.ios || {};
    if (!ios.infoPlist?.ExpoShareIntoAppGroupId && !plugins.some(p => Array.isArray(p) &&
      p[0] === 'expo-sharing' && p[1]?.ios?.enabled && (p[1].ios.appGroupId || ios.bundleIdentifier))) {
      throw new Error('Expo-sharing has failed to fetch the app group id');
    }
  }
  function payloads() {
    group();
    return fs.existsSync(store) ? JSON.parse(fs.readFileSync(store, 'utf8')) : [];
  }
  // Incoming extension files belong to the app until clearSharedPayloads. Keep
  // copies under Caches so clearing the inbox cannot delete the sender's files.
  function receive(incoming) {
    const directory = inbox + randomUUID();
    const items = [];
    try {
      for (const { value, mimeType, shareType } of incoming) {
        if (!['audio', 'video', 'image', 'file'].includes(shareType)) {
          items.push({ value, mimeType, shareType });
          continue;
        }
        const source = files.local(value);
        if (!fs.statSync(source).isFile()) throw new Error('Expected an incoming file');
        const destDir = directory + '/' + items.length;
        fs.mkdirSync(files.local(destDir, true), { recursive: true });
        const dest = destDir + '/' + encodeURIComponent(path.basename(source));
        fs.cpSync(source, files.local(dest, true));
        items.push({ value: dest, mimeType, shareType });
      }
      fs.writeFileSync(store + '.tmp', JSON.stringify(items));
      fs.renameSync(store + '.tmp', store);
    } catch (error) {
      fs.rmSync(files.local(directory, true), { force: true, recursive: true });
      throw error;
    }
    const root = files.local(inbox, true);
    if (fs.existsSync(root)) {
      for (const name of fs.readdirSync(root)) {
        if (inbox + name !== directory) fs.rmSync(files.local(inbox + encodeURIComponent(name), true), { force: true, recursive: true });
      }
    }
  }
  function clean() {
    const root = files.local(cache, true);
    if (!initialized && fs.existsSync(root)) {
      for (const name of fs.readdirSync(root)) fs.rmSync(files.local(cache + encodeURIComponent(name), true), { recursive: true, force: true });
    }
    initialized = true;
    while (completed.length) fs.rmSync(files.local(completed.pop(), true), { recursive: true, force: true });
  }
  return {
    methods: {
      isAvailableAsync: async () => true,
      async shareAsync(uri, options = {}) {
        clean();
        let source;
        try {
          const url = new URL(uri);
          if (url.protocol !== 'file:' || (url.hostname && url.hostname !== 'localhost')) throw new Error();
          source = files.local(uri);
          if (!fs.statSync(source).isFile()) throw new Error();
          fs.accessSync?.(source, fs.constants.R_OK);
        } catch { throw new Error("You don't have access to the provided file"); }
        let name = path.basename(source);
        const ext = extensions.get(options.UTI) || extensions.get(options.mimeType);
        let staged;
        if (ext && path.extname(name) !== '.' + ext) {
          staged = cache + session + '/' + randomUUID();
          fs.mkdirSync(files.local(staged, true), { recursive: true });
          name += '.' + ext;
          const dest = files.local(staged + '/' + encodeURIComponent(name), true);
          try { fs.linkSync(source, dest); } catch { fs.cpSync(source, dest); }
          source = dest;
        }
        try {
          const suffix = path.extname(name);
          const size = fs.statSync(source).size;
          const type = ({ '.txt': 'Text Document', '.pdf': 'PDF Document', '.jpg': 'JPEG Image', '.png': 'PNG Image' })[suffix.toLowerCase()] || 'Document';
          const filePreview = cfg.iosVersion === '26.5' ? { title: name } : {
            title: path.basename(name, suffix), subtitle: type + ' · ' + size + (size === 1 ? ' byte' : ' bytes'),
          };
          await new Promise((resolve, reject) => show({ message: name, filePreview, copyValue: pathToFileURL(source).href }, reject, resolve));
          return null;
        } finally { if (staged) completed.push(staged); }
      },
      getSharedPayloads: () => payloads().map(({ value, mimeType, shareType }) => ({ value, mimeType, shareType })),
      getResolvedSharedPayloadsAsync: async () => Promise.all(payloads().map(async p => {
        if (p.shareType === 'text') return p;
        if (p.shareType === 'url') {
          const url = new URL(p.value);
          if (!['http:', 'https:'].includes(url.protocol) || url.username || url.password) throw new Error('Invalid shared URL');
          const response = await nfetch(url.href, { onHead: head => head.abort() });
          const mime = response.get('content-type')?.split(';')[0] || 'text/plain';
          const type = /html/i.test(mime) ? 'website' : ['audio', 'video', 'image', 'text'].find(t => mime.startsWith(t + '/')) || 'file';
          return { ...p, contentUri: response.url, contentType: type, contentMimeType: mime,
            contentSize: Number(response.get('content-length') ?? -1), originalName: path.basename(new URL(response.url).pathname) };
        }
        const source = files.local(p.value);
        return { ...p, contentUri: p.value, contentSize: fs.statSync(source).size, originalName: path.basename(source),
          contentType: p.shareType, contentMimeType: p.mimeType };
      })),
      clearSharedPayloads() { group(); receive([]); },
    },
    simulate(state, replay) {
      if (!replay && (Array.isArray(state.payloads) || state.payloads === null)) {
        receive(state.payloads || []);
      }
    },
  };
};
