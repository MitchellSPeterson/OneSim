'use strict';

const fs = require('node:fs');
const path = require('node:path');
const { URL, pathToFileURL } = require('node:url');
const { randomUUID } = require('node:crypto');

// Preferred filename extensions as returned by UniformTypeIdentifiers.
const extensions = new Map([
  ['txt', 'public.plain-text', 'text/plain'],
  ['md', 'net.daringfireball.markdown', 'text/markdown'],
  ['csv', 'public.comma-separated-values-text', 'text/csv'],
  ['html', 'public.html', 'text/html'],
  ['css', 'public.css', 'text/css'],
  ['js', 'com.netscape.javascript-source', 'text/javascript'],
  ['xml', 'public.xml', 'application/xml', 'text/xml'],
  ['json', 'public.json', 'application/json'],
  ['pdf', 'com.adobe.pdf', 'application/pdf'],
  ['docx', 'org.openxmlformats.wordprocessingml.document', 'application/vnd.openxmlformats-officedocument.wordprocessingml.document'],
  ['jpeg', 'public.jpeg', 'image/jpeg'],
  ['png', 'public.png', 'image/png'],
  ['gif', 'com.compuserve.gif', 'image/gif'],
  ['heic', 'public.heic', 'image/heic'],
  ['webp', 'org.webmproject.webp', 'image/webp'],
  ['svg', 'public.svg-image', 'image/svg+xml'],
  ['mp3', 'public.mp3', 'audio/mpeg'],
  ['mp4', 'public.mpeg-4', 'video/mp4'],
  ['mov', 'com.apple.quicktime-movie', 'video/quicktime'],
  ['zip', 'public.zip-archive', 'application/zip'],
].flatMap(([ext, ...types]) => types.map(type => [type, ext])));

function fileSize(size) {
  if (!size) return 'Zero KB';
  if (size < 1000) return size + (size === 1 ? ' byte' : ' bytes');
  const units = ['KB', 'MB', 'GB', 'TB', 'PB', 'EB'];
  let index = 0;
  let count = size / 1000;
  while (index < units.length - 1 && count >= 999.5) {
    count /= 1000;
    index++;
  }
  const digits = Math.min(index, 2);
  return new Intl.NumberFormat('en-US', { maximumFractionDigits: digits }).format(count) + ' ' + units[index];
}

module.exports = function sharing(rt, cfg, files, nfetch, show, log = () => {}) {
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
  function removeStaged(uri) {
    try { fs.rmSync(files.local(uri, true), { recursive: true, force: true }); }
    catch { log('OneSim: unable to clean up a staged share'); }
  }
  function clean() {
    if (!initialized) {
      initialized = true;
      try {
        const root = files.local(cache, true);
        if (fs.existsSync(root)) for (const name of fs.readdirSync(root)) removeStaged(cache + encodeURIComponent(name));
      } catch { log('OneSim: unable to access the share staging directory'); }
    }
    while (completed.length) removeStaged(completed.pop());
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
        const ext = extensions.get(options.UTI) || extensions.get(String(options.mimeType).toLowerCase());
        let staged;
        if (ext && path.extname(name) !== '.' + ext) {
          const directory = cache + session + '/' + randomUUID();
          const stagedName = name + '.' + ext;
          try {
            fs.mkdirSync(files.local(directory, true), { recursive: true });
            const dest = files.local(directory + '/' + encodeURIComponent(stagedName), true);
            try { fs.linkSync(source, dest); } catch { fs.cpSync(source, dest); }
            staged = directory;
            source = dest;
            name = stagedName;
          } catch {
            removeStaged(directory);
            log('OneSim: sharing the original file because type staging failed');
          }
        }
        try {
          const suffix = path.extname(name);
          const size = fs.statSync(source).size;
          const type = ({ '.txt': 'Text Document', '.pdf': 'PDF Document', '.jpg': 'JPEG Image', '.jpeg': 'JPEG Image', '.png': 'PNG Image' })[suffix.toLowerCase()] || 'Document';
          const filePreview = {
            title: path.basename(name, suffix), subtitle: type + ' · ' + fileSize(size),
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
        try { receive(state.payloads || []); }
        catch { log('OneSim: sharing simulation rejected an invalid payload'); }
      }
    },
  };
};
