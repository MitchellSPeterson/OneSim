// NativeWind check (issue #193): node frameworks/react-native/guest/run-nativewind.mjs [v4port=8240] [v5port=8241]
// Metro serves examples/expo-nativewind-v4 (react-native-css-interop, Tailwind 3) and -v5 (react-native-css, Tailwind 4).
// Per version: className styles reach the tree, CSS variables (theme, vars(), alpha), cssInterop / styled prop mapping,
// dark mode from the session and from the app's Appearance.setColorScheme toggle, `transition-all` frames and
// `animate-spin`, with no guest errors. Screenshots of the same screens: tests/fixtures/ios27/rn-nativewind-ios.
import { join } from 'node:path';
import { root, run, sleep, startHost, startMetro, walk } from './lib.mjs';

const W = 402, H = 874;
const ok = (m) => console.log('ok:', m);
const rgb = (c) => [(c >>> 16) & 255, (c >>> 8) & 255, c & 255];
const near = (c, want, tol = 3) => c != null && rgb(c).every((v, i) => Math.abs(v - want[i]) <= tol);

// Tailwind's palettes: v3 in sRGB hex, v4 in oklch (what react-native-css resolves it to on iOS).
const PALETTE = {
  v4: { emerald500: [16, 185, 129], violet500: [139, 92, 246], rose500: [244, 63, 94], rose400: [251, 113, 133], white: [255, 255, 255], black: [0, 0, 0], zinc900: [24, 24, 27] },
  v5: { emerald500: [0, 188, 125], violet500: [142, 81, 255], rose500: [255, 32, 86], rose400: [255, 99, 126], white: [255, 255, 255], black: [0, 0, 0], zinc900: [24, 24, 27] },
};

async function check(v, port, appearance) {
  const p = PALETTE[v];
  const frames = [];
  const h = startHost({ SIMCORE_METRO_URL: `http://localhost:${port}`, SIMCORE_VIEWPORT: `${W}x${H}`, SIMCORE_HMR: '0', SIMCORE_APPEARANCE: appearance }, (s, m) => {
    const fr = {};
    walk(m.root, (n) => { fr[n.id] = [0, 0, W, H]; });
    s.send({ type: 'layout', frames: fr });
    const box = find(m.root, 'transition-box'), spin = find(m.root, 'spin-box');
    frames.push({ t: Date.now(), bg: box?.props.backgroundColor, w: box?.props.width, rot: spin?.props.transform });
  });
  const find = (tree, id) => { let r; walk(tree, (n) => { if (n.props.testID === id) r = n; }); return r; };
  const node = (id) => { const n = find(h.tree, id); if (!n) throw new Error(`${v}: no testID ${id}`); return n; };
  const until = async (pred, what, ms) => { await h.until(() => h.errors.length || pred(), what, ms); if (h.errors.length) throw new Error(`${v}: ${h.errors[0]}`); };
  const label = `${v} (${appearance})`;

  await until(() => h.text.includes(`NativeWind ${v}`) && h.text.includes('Theme: '), `${label} first render`, 120000);
  await sleep(300);
  const dark = appearance === 'dark';
  const screen = node('screen').props.backgroundColor;
  if (!near(screen, dark ? p.black : p.white)) throw new Error(`${label}: screen bg-white dark:bg-black is ${screen?.toString(16)}`);
  if (!h.text.includes(`Theme: ${appearance}`)) throw new Error(`${label}: useColorScheme should report ${appearance}: ${h.text}`);
  ok(`${label}: className and dark: variant follow the session appearance (screen ${rgb(screen)})`);

  if (!near(node('vars-box').props.backgroundColor, [225, 29, 72])) throw new Error(`${label}: vars() override: ${node('vars-box').props.backgroundColor?.toString(16)}`);
  ok(`${label}: vars() overrides the --brand CSS variable for its subtree`);
  if (!near(node('dot').props.backgroundColor, dark ? p.rose400 : p.rose500)) throw new Error(`${label}: interop tint: ${node('dot').props.backgroundColor?.toString(16)}`);
  ok(`${label}: ${v === 'v4' ? 'cssInterop nativeStyleToProp' : 'styled nativeStyleMapping'} maps the text color to the tint prop`);
  const meter = node('meter'), fill = node('meter-fill');
  if (meter.props.height !== 7 /* h-2 = 0.5rem, rem = 14 in both */ || meter.props.overflow !== 'hidden' || !near(fill.props.backgroundColor, p.emerald500)) {
    throw new Error(`${label}: two class name props on one component: ${JSON.stringify([meter.props, fill.props])}`);
  }
  ok(`${label}: two className props (trackClassName, fillClassName) each reach their own style prop`);

  if (dark) return h.kill();

  // The app's own toggle: Appearance.setColorScheme('dark') restyles everything and reports dark.
  h.tap('Theme: light');
  await until(() => h.text.includes('Theme: dark'), `${label} toggle`);
  await sleep(200);
  if (!near(node('screen').props.backgroundColor, p.black)) throw new Error(`${label}: Appearance.setColorScheme('dark') left the screen ${node('screen').props.backgroundColor?.toString(16)}`);
  if (h.tree.props.__simcoreUserInterfaceStyle !== 'dark') throw new Error(`${label}: root should carry __simcoreUserInterfaceStyle dark (docs/protocol.md §H)`);
  ok(`${label}: Appearance.setColorScheme toggles dark: variants`);
  h.tap('Theme: dark');
  await until(() => h.text.includes('Theme: light'), `${label} toggle back`);
  await sleep(200);
  if (!near(node('screen').props.backgroundColor, p.white)) throw new Error(`${label}: toggling back left the screen dark`);
  if (h.tree.props.__simcoreUserInterfaceStyle !== 'light') throw new Error(`${label}: root override should be light after toggling back`);
  ok(`${label}: and back to light`);

  // transition-all (Tailwind's 150 ms, cubic-bezier(0.4, 0, 0.2, 1)) from emerald to violet.
  await sleep(300);
  frames.length = 0;
  h.tap('Transition');
  await until(() => h.text.includes('On'), `${label} transition state`);
  await sleep(700);
  const bgs = frames.map((f) => f.bg).filter((c) => c != null);
  const steps = new Set(bgs.filter((c) => !near(c, p.emerald500, 1) && !near(c, p.violet500, 1)));
  if (!near(bgs.at(-1), p.violet500)) throw new Error(`${label}: transition ends at ${rgb(bgs.at(-1) ?? 0)}`);
  if (steps.size < 3) throw new Error(`${label}: backgroundColor should pass through intermediate colors, saw ${[...new Set(bgs)].map((c) => rgb(c).join(',')).join(' ')}`);
  const widths = [...new Set(frames.map((f) => f.w).filter((w) => w != null))];
  const w0 = 84, w1 = 140; // w-24 / w-40 at rem 14
  if (widths.at(-1) !== w1) throw new Error(`${label}: width ends at ${widths.at(-1)}, want ${w1}`);
  // css-interop transitions only the properties it knows how to animate and snaps width; react-native-css runs Reanimated
  // CSS transitions, which interpolate every property (as the real iPhone shows).
  if (v === 'v5' && !widths.some((w) => w > w0 && w < w1)) throw new Error(`${label}: width should animate: ${widths}`);
  ok(`${label}: transition-all animates backgroundColor through ${steps.size} colors${v === 'v5' ? ` and width through ${widths.length} values` : ''}`);
  // Reanimated hands props untouched for a second back to React (getSettledUpdates) and drops them from its overlay:
  // the end state has to survive that.
  await sleep(1800);
  const settled = node('transition-box').props;
  if (!near(settled.backgroundColor, p.violet500) || settled.width !== w1) throw new Error(`${label}: after settling the box is ${rgb(settled.backgroundColor ?? 0)} ${settled.width}`);
  ok(`${label}: the end state survives Reanimated's settled-props handoff`);

  // animate-spin: an infinite linear rotation.
  frames.length = 0;
  h.tap('Spin');
  await sleep(600);
  const angles = [...new Set(frames.map((f) => JSON.stringify(f.rot)).filter((r) => r && r.includes('rotate')))];
  if (angles.length < 4) throw new Error(`${label}: animate-spin should rotate, saw ${angles.slice(0, 5)}`);
  ok(`${label}: animate-spin rotates (${angles.length} distinct angles in 600 ms)`);
  if (h.errors.length) throw new Error(`${label}: ${h.errors[0]}`);
  h.kill();
}

run(async () => {
  const ports = { v4: Number(process.argv[2]) || 8240, v5: Number(process.argv[3]) || 8241 };
  for (const v of ['v4', 'v5']) {
    await startMetro(join(root, `examples/expo-nativewind-${v}`), ports[v]);
    await check(v, ports[v], 'light');
    await check(v, ports[v], 'dark');
  }
}, 600000);
