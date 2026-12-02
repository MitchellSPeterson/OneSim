// App-independent OneSim controls. The existing RN tree draws and hit-tests the native view;
// the footer is decorative and interprets touches in the video's own coordinate space.
'use strict';
module.exports = function playbackViews(rt, players) {
  const video = 'ViewManagerAdapter_ExpoVideo_VideoView', route = 'ViewManagerAdapter_ExpoVideo_VideoAirPlayButtonView';
  let fullscreen = null, presented = null;
  function present(tag, enter) {
    const n = rt.nodes.get(tag);
    if (!n || !rt.parents.has(tag)) throw new Error('VideoView is not mounted');
    if (enter === (fullscreen === tag)) return;
    if (enter && fullscreen != null) present(fullscreen, false);
    fullscreen = enter ? tag : null;
    rt.scheduleEmit();
    rt.ev(tag, enter ? 'topFullscreenEnter' : 'topFullscreenExit', {});
  }
  const piece = (id, component, props, children = []) => ({ kind: 'rn', id, component, props, children });
  function decorate(view) {
    const { id, component, props } = view;
    const label = (key, text) => piece(id + key, 'RCTText', { color: 0xffffffff, fontSize: 14, fontWeight: '600' }, [
      piece(id + key + '-text', 'RCTRawText', { text })]);
    if (component === route) {
      props.onClick = true; props.accessibilityLabel ||= 'Playback routes';
      const glyph = label('-route', '↗');
      glyph.props.color = props.tint ?? 0xff395f73;
      view.children = [glyph]; return;
    }
    if (component !== video) return;
    props.overflow = 'hidden';
    props.backgroundColor ??= 0xff000000;
    const player = players.get(props.player);
    const expanded = Number(id) === fullscreen;
    if (props.nativeControls !== false) {
      props.onClick = true;
      props.accessibilityLabel ||= 'Video playback controls';
      const progress = player?.duration ? player.currentTime / player.duration : 0;
      view.children = [piece(id + '-controls', 'RCTView', { position: 'absolute', left: 0, right: 0, bottom: 0, height: 36,
        paddingHorizontal: 10, flexDirection: 'row', alignItems: 'center', gap: 12, backgroundColor: 0xd5202935 }, [
        label('-toggle', player?.playing ? 'Pause' : 'Play'),
        piece(id + '-rail', 'RCTView', { flex: 1, height: 3, backgroundColor: 0xff77828f }, [
          piece(id + '-progress', 'RCTView', { height: 3, width: (100 * progress) + '%', backgroundColor: 0xffa6ede1 })]),
        ...(expanded || props.fullscreenOptions?.enable !== false ? [label('-size', expanded ? 'Close' : 'Expand')] : []),
      ])];
    }
    if (expanded) presented = { ...view, props: { ...props, position: 'absolute', top: 0, left: 0, width: rt.window.width, height: rt.window.height,
      margin: 0, backgroundColor: 0xff000000 } };
  }
  return { decorate, finish(root) {
    if (presented) { root.children = [presented]; presented = null; }
    else if (fullscreen != null) {
      const tag = fullscreen;
      fullscreen = null;
      rt.ev(tag, 'topFullscreenExit', {});
    }
  }, prototypes: {
    enterFullscreen: async function () { present(this.nativeTag, true); },
    exitFullscreen: async function () { present(this.nativeTag, false); },
  }, touch(n, m) {
    if (n.viewName === route) {
      if (m.phase === 'end') { rt.ev(m.tag, 'topBeginPresentingRoutes', {}); rt.ev(m.tag, 'topEndPresentingRoutes', {}); }
      return true;
    }
    if (n.viewName !== video || n.props.nativeControls === false) return false;
    if (m.phase !== 'end') return true;
    const frame = rt.frames[m.tag], p = players.get(n.props.player);
    if (!frame || !p || m.ly < frame[3] - 36) return true;
    if (m.lx < 52) p.playing ? p.pause() : p.play();
    else if (m.lx >= frame[2] - 64 && (fullscreen === m.tag || n.props.fullscreenOptions?.enable !== false)) present(m.tag, fullscreen !== m.tag);
    else if (!n.props.requiresLinearPlayback) p.currentTime = p.duration * (m.lx - 52) / Math.max(1, frame[2] - 116);
    return true;
  } };
};
