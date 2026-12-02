// Boots the stock wrappers against a loopback-only PKCE authorization server.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { createServer } from 'node:http';
import { join } from 'node:path';
import { root, run, startHost, startMetro, onCleanup } from './lib.mjs';

run(async () => {
  let challenge, exchanged = false, validState = false;
  const server = createServer(async (req, res) => {
    const url = new URL(req.url, issuer);
    if (url.pathname === '/authorize') {
      challenge = url.searchParams.get('code_challenge');
      const redirect = new URL(url.searchParams.get('redirect_uri'));
      redirect.searchParams.set('state', validState ? url.searchParams.get('state') : 'mismatch');
      redirect.searchParams.set('code', 'fixture-code');
      res.writeHead(302, { Location: redirect.href }).end();
    } else if (url.pathname === '/token') {
      let body = '';
      for await (const chunk of req) body += chunk;
      const data = new URLSearchParams(body);
      exchanged = data.get('code') === 'fixture-code' &&
        createHash('sha256').update(data.get('code_verifier') || '').digest('base64url') === challenge;
      res.writeHead(200, { 'Content-Type': 'application/json' }).end(JSON.stringify(
        exchanged ? { access_token: 'fixture-token', token_type: 'Bearer' } : { error: 'invalid_grant' }));
    } else res.writeHead(200, { 'Content-Type': 'application/json' }).end(JSON.stringify({
      authorization_endpoint: issuer + '/authorize', token_endpoint: issuer + '/token',
    }));
  });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  onCleanup(() => server.close());
  const issuer = 'http://127.0.0.1:' + server.address().port;
  process.env.EXPO_PUBLIC_LOCAL_ISSUER = issuer;
  const port = Number(process.argv[2]) || 8247;
  await startMetro(join(root, 'examples/expo-web-share'), port);
  const h = startHost({ SIMCORE_METRO_URL: 'http://localhost:' + port, SIMCORE_HMR: '0' });
  await h.until(() => h.text.endsWith('Ready'), 'initial tree');
  const panel = async label => {
    h.tap(label);
    await h.until(() => h.layers?.length, label + ' panel');
    return h.layers.at(-1);
  };
  const act = id => h.send({ type: 'action', id });
  const button = (p, label) => p.content.children.find(c => c.label?.text === label).action;
  act(button(await panel('Open browser'), 'Done'));
  await h.until(() => h.text.endsWith('cancel'), 'browser cancel');
  h.send({ type: 'simulate', module: 'webbrowser', state: { follow: true } });
  act(button(await panel('Sign in'), 'Continue'));
  await h.until(() => h.text.endsWith('error'), 'stock AuthRequest rejects a mismatched state');
  assert.equal(exchanged, false);
  validState = true;
  await panel('Sign in');
  h.send({ type: 'reload' });
  await h.until(() => h.text.endsWith('Ready') && h.layers.length === 0, 'reload clears pending consent');
  act(button(await panel('Sign in'), 'Continue'));
  await h.until(() => h.text.endsWith('Signed in'), 'discovery, authorization and token exchange');
  assert.ok(exchanged);
  act((await panel('Share file')).dismiss);
  await h.until(() => h.text.endsWith('File sheet closed'), 'file completion');
  const share = await panel('Share message');
  act(share.activities.More);
  await h.until(() => h.layers[0]?.title === 'Apps', 'activity list');
  act(h.layers[0].actions.at(-1).action);
  await h.until(() => h.layers[0]?.copy === share.copy, 'More returns to original sheet');
  act(share.copy);
  await h.until(() => h.text.endsWith('sharedAction'), 'RN Share completion');
  assert.doesNotMatch(JSON.stringify(h.events), /fixture-code|fixture-token|code_challenge=/);
  console.log('Stock browser, OAuth discovery and PKCE exchange, file share, and RN Share passed');
}, 120000);
