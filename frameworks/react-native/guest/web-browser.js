'use strict';

const { URL } = require('node:url');
const authCookies = require('./auth-cookies.js');

function parse(value, base) {
  try { return new URL(value, base); } catch { return null; }
}

function web(url) {
  return url && ['https:', 'http:'].includes(url.protocol);
}

function callback(url, redirect, universal, anyPath) {
  if (!url || !redirect || url.protocol !== redirect.protocol) return false;
  if (!web(redirect)) return true;
  if (url.username || url.password) return false;
  if (universal && redirect.protocol === 'https:') {
    return url.hostname === redirect.hostname && (anyPath || url.pathname === redirect.pathname);
  }
  // Match the configured endpoint for simulated HTTP(S) callbacks. Intermediate
  // redirects along the same protocol must not complete the session.
  return url.host === redirect.host && url.pathname === redirect.pathname;
}

function color(value) {
  if (typeof value !== 'number') return null;
  return { r: ((value >>> 16) & 255) / 255, g: ((value >>> 8) & 255) / 255,
    b: (value & 255) / 255, a: ((value >>> 24) & 255) / 255 };
}

function loopback(url) {
  return web(url) && !url.username && !url.password && ['localhost', '127.0.0.1', '[::1]'].includes(url.hostname);
}

module.exports = function webBrowser(rt, { node, sendEvent, nfetch, cfg }, nextId, nativeHost, shareURL) {
  const sessions = [];
  let browserSession;
  let follow = false;
  const event = method => sendEvent('module.called', { module: 'ExpoWebBrowser', method, args: [] });
  function finish(s, result) {
    if (!sessions.includes(s)) return;
    sessions.splice(sessions.indexOf(s), 1);
    if (!s.auth) browserSession = undefined;
    const index = rt.alerts.indexOf(s.panel);
    if (index >= 0) rt.alerts.splice(index, 1);
    s.request?.abort();
    rt.scheduleEmit();
    s.resolve(result);
  }
  function navigate(s, url) {
    if (!sessions.includes(s) || !url || s.consent) return false;
    event('navigate');
    if (s.auth && callback(url, s.redirect, s.options.preferUniversalLinks, s.anyPath)) {
      finish(s, { type: 'success', url: url.href, error: null });
      return true;
    }
    if (web(url)) {
      if (!s.auth) {
        s.history.splice(s.position + 1);
        s.history.push(url);
        s.position++;
      }
      s.url = url;
      present(s);
    }
    return false;
  }
  // Only a locally controlled identity provider is fetched. Other destinations can
  // be presented or supplied by modules.simulate without making a network request.
  async function followLocal(s) {
    const initial = s.url;
    if (!nativeHost || !follow || !loopback(initial)) return;
    try {
      const jar = authCookies(cfg.dataDir, s.options.preferEphemeralSession);
      let url = initial;
      let firstOrigin = true;
      for (let redirects = 0; redirects <= 20 && loopback(url); redirects++) {
        const headers = new node.Headers(firstOrigin ? s.options.additionalHeaderFields : undefined);
        const cookie = firstOrigin && jar.header(url);
        if (cookie && !headers.has('cookie')) headers.set('cookie', cookie);
        s.request = nfetch(url.href, { redirect: 'manual', headers: [...headers], onHead: head => head.abort() });
        const response = await s.request;
        const location = response.get('location');
        if (!sessions.includes(s) || rt.dead) return;
        if (firstOrigin) for (const [key, value] of response.headers) {
          if (key === 'set-cookie') jar.store(url, value);
        }
        if (!location || ![301, 302, 303, 307, 308].includes(response.status)) return;
        url = parse(location, url);
        if (navigate(s, url) || !loopback(url)) return;
        firstOrigin &&= url.origin === initial.origin;
      }
    } catch { /* Connection failures leave the panel available for dismissal. */ }
  }
  function present(s) {
    const previous = rt.alerts.indexOf(s.panel);
    const run = new Map();
    const id = 'web-panel-' + s.id;
    const label = (key, text, modifiers = []) => ({ kind: 'text', id: id + '-' + key, text, modifiers });
    const controlColor = color(s.options.controlsColor);
    const tint = controlColor ? [{ foregroundColor: controlColor }] : [];
    const button = (text, onTap) => {
      const action = nextId();
      run.set(action, onTap);
      return { kind: 'button', id: id + '-' + action, action, label: label(action + '-label', text, tint) };
    };
    const title = s.consent ? 'OneSim sign-in request' : s.auth ? 'OneSim sign-in session' : 'OneSim browser';
    const cancel = button(s.auth ? 'Cancel' : ({ cancel: 'Cancel', close: 'Close' }[s.options.dismissButtonStyle] || 'Done'),
      () => finish(s, s.auth ? { type: 'cancel', url: null, error: 'The operation couldn’t be completed. (com.apple.AuthenticationServices.WebAuthenticationSession error 1.)' } : { type: 'cancel' }));
    const children = [label('title', title, [{ font: { style: 'headline' } }]), label('host', s.url.host), cancel];
    if (!s.auth) {
      const controls = [];
      const move = step => { s.position += step; s.url = s.history[s.position]; present(s); };
      if (s.position > 0) controls.push(button('Back', () => move(-1)));
      if (s.position + 1 < s.history.length) controls.push(button('Forward', () => move(1)));
      if (shareURL) controls.push(button('Share link', () => { present(s); shareURL(s.url.href); }));
      const toolbar = color(s.options.toolbarColor);
      const modifiers = toolbar ? [{ backgroundPaint: toolbar }] : [];
      children.push({ kind: 'hstack', id: id + '-navigation', modifiers, spacing: 16, children: controls });
    }
    if (s.consent) children.push(button('Continue', () => {
      s.consent = false;
      present(s);
      void followLocal(s);
    }));
    const content = { kind: 'vstack', id, spacing: 18, children };
    const sheet = s.consent || ['pageSheet', 'formSheet', 'popover', 'automatic'].includes(s.options.presentationStyle);
    s.panel = { kind: 'webBrowser', run, layer: sheet
      ? { kind: 'sheet', content, dismiss: cancel.action, detents: [{ kind: s.options.presentationStyle === 'pageSheet' ? 'large' : 'medium' }] }
      : { kind: 'cover', content } };
    if (previous >= 0) rt.alerts.splice(previous, 1, s.panel);
    else rt.alerts.push(s.panel);
    rt.scheduleEmit();
  }
  const currentAuth = () => sessions.find(s => s.auth);
  function open(auth, url, redirect, options = {}) {
    if (auth && currentAuth()) throw new Error('Another web browser is already open');
    if (!auth && browserSession) {
      if (!browserSession.presented) return { type: 'locked' };
      browserSession = undefined;
    }
    const address = parse(url);
    if (!web(address)) throw new Error(auth ? 'The authentication session could not be started.' : 'The provided URL is not valid.');
    event(auth ? 'openAuthSessionAsync' : 'openBrowserAsync');
    return new Promise(resolve => {
      const s = { id: nextId(), auth, url: address, redirect: parse(redirect), anyPath: /^https:\/\/[^/?#]+(?:[?#]|$)/i.test(redirect), options, resolve,
        history: [address], position: 0, consent: auth && !options.preferEphemeralSession, presented: false };
      sessions.push(s);
      if (!auth) browserSession = s;
      present(s);
      node.setImmediate(() => { s.presented = true; });
      if (auth && !s.consent) void followLocal(s);
    });
  }
  return {
    methods: {
      openBrowserAsync: async (url, options) => open(false, url, null, options),
      openAuthSessionAsync: async (url, redirect, options) => open(true, url, redirect, options),
      dismissBrowser: async () => {
        const browser = browserSession;
        if (!browser) throw new Error('There is no web browser to dismiss');
        const result = { type: 'dismiss' };
        finish(browser, result);
        return result;
      },
      dismissAuthSession: async () => { const s = currentAuth(); if (s) finish(s, { type: 'dismiss' }); },
      warmUpAsync: async () => {}, coolDownAsync: async () => {},
      mayInitWithUrlAsync: async () => {}, getCustomTabsSupportingBrowsers: async () => {},
    },
    simulate(state, replay) {
      if (typeof state.follow === 'boolean') follow = state.follow;
      const s = sessions.at(-1);
      if (s && !replay && typeof state.navigate === 'string') navigate(s, parse(state.navigate, s.url));
    },
  };
};
