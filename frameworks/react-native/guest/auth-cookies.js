'use strict';

const fs = require('node:fs');
const path = require('node:path');

// Local OAuth fixtures have an origin-isolated store. A cookie never travels to
// another port, scheme or host, even when a Domain attribute would allow that.
module.exports = function authCookies(dataDir, ephemeral) {
  const file = path.join(dataDir, 'webauth-cookies.json');
  let cookies = [];
  if (!ephemeral && fs.existsSync(file)) cookies = JSON.parse(fs.readFileSync(file, 'utf8'));
  function store(url, line) {
    const [pair, ...attrs] = line.split(';').map(s => s.trim());
    const i = pair.indexOf('=');
    if (i <= 0) return;
    const name = pair.slice(0, i);
    const attributes = new Map(attrs.map(s => {
      const eq = s.indexOf('=');
      return eq < 0 ? [s.toLowerCase(), ''] : [s.slice(0, eq).toLowerCase(), s.slice(eq + 1)];
    }));
    const domain = attributes.get('domain')?.replace(/^\./, '').toLowerCase();
    if (domain && domain !== url.hostname) return;
    const secure = attributes.has('secure');
    if (secure && url.protocol !== 'https:') return;
    const specified = attributes.get('path');
    const scope = specified?.startsWith('/') ? specified : url.pathname.slice(0, url.pathname.lastIndexOf('/')) || '/';
    const age = attributes.get('max-age');
    const expires = /^-?\d+$/.test(age) ? Date.now() + Number(age) * 1000 : Date.parse(attributes.get('expires'));
    cookies = cookies.filter(c => !(c.origin === url.origin && c.path === scope && c.name === name));
    if (!(expires <= Date.now())) cookies.push({ name, value: pair.slice(i + 1), origin: url.origin, path: scope, secure, expires: expires || null });
    if (!ephemeral) fs.writeFileSync(file, JSON.stringify(cookies), { mode: 0o600 });
  }
  return {
    store,
    header(url) {
      return cookies.filter(c => c.origin === url.origin && (!c.secure || url.protocol === 'https:') &&
        (!c.expires || c.expires > Date.now()) && (url.pathname === c.path ||
        url.pathname.startsWith(c.path.endsWith('/') ? c.path : c.path + '/')))
        .sort((a, b) => b.path.length - a.path.length).map(c => c.name + '=' + c.value).join('; ');
    },
  };
};
