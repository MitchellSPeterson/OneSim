'use strict';
const { pathToFileURL } = require('node:url');

const clamp = (number, min, max) => Number.isNaN(number) ? min : Math.max(min, Math.min(number, max));
const key = src => typeof src === 'string' ? src : src?.uri;
const emptyTracks = () => ({ availableVideoTracks: [], availableAudioTracks: [], availableSubtitleTracks: [] });

module.exports = function playback(rt, h, images, permissions, backend = require('./playback-backend.js')(h, permissions.files)) {
  const { node, expo: { SharedObject } } = h;
  const players = new Map(), preload = new Map(), views = new Map();
  const now = () => node.performance.now() / 1000;
  const mounted = new Set();
  const mode = {};
  const controls = require('./playback-views.js')(rt, players);
  let nextId = 0, active = true;

  function load(source) {
    const controller = new node.AbortController();
    return { controller, promise: backend.probe(source, controller.signal) };
  }

  function clearPreload(sourceKey) {
    const loading = preload.get(sourceKey);
    preload.delete(sourceKey);
    loading?.controller.abort();
    loading?.promise.then(info => backend.retire(info), () => {});
  }

  class Player extends SharedObject {
    constructor(kind, source, interval) {
      super();
      this.kind = kind;
      this.__expo_shared_object_id__ = ++nextId;
      this.id = kind === 'video' ? this.__expo_shared_object_id__ : node.randomUUID();
      this.interval = interval;
      this.position = 0;
      this.anchor = now();
      this.playing = false;
      this.loop = false;
      this._rate = 1;
      this._volume = 1;
      this._muted = false;
      this.shouldCorrectPitch = true;
      this.duration = 0;
      this.status = 'idle';
      this.generation = 0;
      this.isLive = false;
      this.currentOffsetFromLive = null;
      this.currentLiveTimestamp = null;
      Object.assign(this, emptyTracks());
      players.set(this.__expo_shared_object_id__, this);
      if (source != null) this.replaceAsync(source).catch(() => {});
    }
    get isLoaded() { return this.status === 'readyToPlay'; }
    get isBuffering() { return this.status === 'loading'; }
    get paused() { return !this.playing; }
    get currentTime() { return clamp(this.position + (this.playing ? (now() - this.anchor) * this._rate : 0), 0, this.duration); }
    set currentTime(time) { this.seekTo(time); }
    get currentStatus() {
      return { id: this.id, currentTime: this.currentTime, duration: this.duration, playing: this.playing, loop: this.loop,
        playbackState: this.isLoaded ? 'readyToPlay' : this.error ? 'failed' : 'unknown',
        timeControlStatus: this.playing ? 'playing' : 'paused', reasonForWaitingToPlay: 'unknown', mute: this.muted,
        didJustFinish: false, isLoaded: this.isLoaded, playbackRate: this.playbackRate, shouldCorrectPitch: this.shouldCorrectPitch,
        isBuffering: this.isBuffering, isLive: false, currentOffsetFromLive: null, error: this.error || null };
    }
    notify(extra) {
      if (this.kind !== 'video' && !this.released) this.emit(this.kind === 'playlist' ? 'playlistStatusUpdate' : 'playbackStatusUpdate', { ...this.currentStatus, ...extra });
    }
    change(field, value, event, property = field) {
      const old = this[field];
      if (old === value) return;
      this[field] = value;
      if (this.kind === 'video') this.emit(event, { [property]: value, ['old' + property[0].toUpperCase() + property.slice(1)]: old });
    }
    state(status, error) {
      const oldStatus = this.status;
      this.status = status;
      this.error = error;
      if (this.kind === 'video' && oldStatus !== status) this.emit('statusChange', { status, oldStatus, error: error ? { message: error } : null });
      this.notify();
      rt.scheduleEmit();
    }
    replace(source) { this.replaceAsync(source).catch(() => {}); }
    async replaceAsync(source) {
      if (this.released) return;
      const generation = ++this.generation, oldSource = this.source;
      const oldAudio = this.availableAudioTracks, oldSubtitles = this.availableSubtitleTracks, oldVideoTrack = this.videoTrack ?? null;
      const resume = this.playing || this.pendingPlay;
      this.pause();
      this.pendingPlay = source != null && resume;
      this.source = source;
      this.pendingTime = 0;
      this.position = this.duration = 0;
      this.releaseMedia();
      Object.assign(this, emptyTracks(), { videoTrack: null, _audioTrack: null, _subtitleTrack: null });
      if (this.kind === 'video') this.emit('sourceChange', { source, oldSource });
      this.state(source == null ? 'idle' : 'loading');
      if (source == null) return;
      try {
        const cached = this.kind === 'audio' && preload.get(key(source));
        if (cached) preload.delete(key(source));
        this.loading = cached || load(source);
        const info = await this.loading.promise;
        if (generation !== this.generation) {
          backend.retire(info);
          return;
        }
        this.loading = null;
        this.info = info;
        this.duration = info.duration;
        this.position = clamp(this.pendingTime, 0, this.duration);
        for (const name of Object.keys(emptyTracks())) this[name] = info[name];
        this.videoTrack = this.availableVideoTracks[0] || null;
        this._audioTrack = this.availableAudioTracks.find(t => t.isDefault) || this.availableAudioTracks[0] || null;
        this.state('readyToPlay');
        if (this.kind === 'video') this.emit('sourceLoad', { videoSource: source, duration: this.duration, availableVideoTracks: this.availableVideoTracks, availableAudioTracks: this.availableAudioTracks, availableSubtitleTracks: this.availableSubtitleTracks });
        if (this.kind === 'video') {
          this.emit('availableAudioTracksChange', { availableAudioTracks: this.availableAudioTracks, oldAvailableAudioTracks: oldAudio });
          this.emit('availableSubtitleTracksChange', { availableSubtitleTracks: this.availableSubtitleTracks, oldAvailableSubtitleTracks: oldSubtitles });
          if (oldVideoTrack !== this.videoTrack) this.emit('videoTrackChange', { videoTrack: this.videoTrack, oldVideoTrack });
        }
        if (this.pendingPlay) this.play();
      } catch (e) {
        if (generation !== this.generation) return;
        this.loading = null;
        this.pendingPlay = false;
        h.log('OneSim playback: ' + e.message);
        this.state('error', e.message);
        throw e;
      }
    }
    output() {
      if (!backend.audible || !this.info) return;
      const info = this.info;
      const method = this.playing ? 'output' : 'stop';
      const args = { path: info.path, player: this.__expo_shared_object_id__, time: this.currentTime, volume: this.muted ? 0 : this.volume, rate: this.playbackRate };
      backend.useSource(info, () => backend.native(method, args)).catch(e => h.log(e.message));
    }
    play() {
      if (this.released || this.playing || (!active && this.kind !== 'video')) return;
      if (!this.isLoaded) { this.pendingPlay = this.isBuffering; return; }
      this.pendingPlay = false;
      if (!this._rate) this._rate = 1;
      this.anchor = now();
      this.change('playing', true, 'playingChange', 'isPlaying');
      this.output();
      this.notify();
      this.schedule();
      this.scheduleSample(0);
      rt.scheduleEmit();
    }
    pause() {
      this.pendingPlay = false;
      node.clearTimeout(this.timer); node.clearTimeout(this.sampleTimer);
      if (!this.playing) return;
      this.position = this.currentTime;
      this.change('playing', false, 'playingChange', 'isPlaying');
      this.output();
      this.notify();
      rt.scheduleEmit();
    }
    schedule() {
      node.clearTimeout(this.timer);
      if (!this.playing || this.released) return;
      const remaining = Math.max(0, (this.duration - this.currentTime) / this._rate * 1000);
      const interval = this.interval > 0 ? this.interval : Infinity;
      this.timer = node.setTimeout(() => {
        if (this.currentTime >= this.duration || remaining < 1) this.ended();
        else {
          if (this.kind === 'video') this.emit('timeUpdate', { currentTime: this.currentTime, bufferedPosition: this.duration, currentLiveTimestamp: null, currentOffsetFromLive: null });
          this.notify();
          this.schedule();
        }
      }, Math.max(1, Math.min(remaining, interval, 2147483647)));
    }
    ended() {
      this.position = this.duration;
      this.anchor = now();
      if (this.kind === 'video') this.emit('playToEnd');
      if (this.loop === true && this.duration > 0) this.seekTo(0);
      else { this.pause(); this.notify({ didJustFinish: true }); }
    }
    async seekTo(time) {
      if (this.isBuffering) this.pendingTime = Number(time);
      this.position = clamp(Number(time), 0, this.duration);
      this.anchor = now();
      this.output();
      this.schedule();
      this.notify();
      rt.scheduleEmit();
    }
    get playbackRate() { return this._rate; }
    set playbackRate(rate) { this.setPlaybackRate(rate); }
    setPlaybackRate(rate, quality) {
      this.position = this.currentTime;
      this.anchor = now();
      this.pitchCorrectionQuality = quality;
      const value = this.kind === 'video' ? (Number.isFinite(rate) ? Math.max(0, rate) : 1) : clamp(rate, this.kind === 'playlist' ? 0.1 : 0, 2);
      this.change('_rate', value, 'playbackRateChange', 'playbackRate');
      if (!value) this.pause();
      this.schedule(); this.output(); this.notify();
    }
    get muted() { return this._muted; }
    set muted(value) { this.change('_muted', !!value, 'mutedChange', 'muted'); this.output(); this.notify(); }
    get volume() { return this._volume; }
    set volume(value) { this.change('_volume', clamp(value, 0, 1), 'volumeChange', 'volume'); this.output(); this.notify(); }
    get isAudioSamplingSupported() { return backend.sampling; }
    setAudioSamplingEnabled(enabled) {
      this.sampling = !!enabled && backend.sampling;
      this.scheduleSample(0);
    }
    scheduleSample(delay) {
      node.clearTimeout(this.sampleTimer);
      if (this.sampling && this.playing && !this.samplePending) this.sampleTimer = node.setTimeout(() => this.sample(), delay);
    }
    async sample() {
      const generation = this.generation, timestamp = this.currentTime;
      const info = this.info;
      this.samplePending = true;
      let delay = 0;
      try {
        const { channels, sampleRate } = await backend.useSource(info, () => backend.native('sample', { path: info.path, time: timestamp }));
        if (generation === this.generation && this.sampling && this.playing) {
          this.emit('audioSampleUpdate', { channels, timestamp });
          delay = Math.max(1, ((channels[0]?.frames.length || 1024) / sampleRate / this.playbackRate - (this.currentTime - timestamp) / this.playbackRate) * 1000);
        }
      } catch (e) {
        if (generation === this.generation) this.sampling = false;
        h.log(e.message);
      } finally {
        this.samplePending = false;
        this.scheduleSample(delay);
      }
    }
    setActiveForLockScreen(active, metadata, options) { this.lockScreen = active ? { metadata, options } : null; }
    updateLockScreenMetadata(metadata) { if (this.lockScreen) this.lockScreen.metadata = metadata; }
    clearLockScreenControls() { this.lockScreen = null; }
    remove() { this.release(); }
    releaseMedia() {
      this.loading?.controller.abort();
      this.loading = null;
      backend.retire(this.info);
      backend.releaseFrame(this.frame);
      backend.releaseFrame(this.previousFrame);
      this.info = this.frame = this.previousFrame = this.frameInfo = null;
    }
    release() {
      if (this.released) return;
      this.pause();
      node.clearTimeout(this.redraw);
      this.generation++;
      this.released = true;
      this.releaseMedia();
      players.delete(this.__expo_shared_object_id__);
      super.release();
    }
  }

  class AudioPlayer extends Player {
    constructor(source, interval = 500, keepAudioSessionActive = false, preferredForwardBufferDuration = 0, allowsExternalPlayback = true) {
      super('audio', source, interval);
      Object.assign(this, { keepAudioSessionActive, preferredForwardBufferDuration, allowsExternalPlayback });
    }
  }
  class AudioPlaylist extends Player {
    constructor(sources = [], interval = 500, loop = 'none') {
      super('playlist', null, interval);
      this.items = Array.from(sources);
      this.currentIndex = 0;
      this.loop = loop;
      this.replace(this.items[0]);
    }
    get sources() { return this.items.slice(); }
    get trackCount() { return this.items.length; }
    get currentStatus() {
      return { id: this.id, currentIndex: this.currentIndex, trackCount: this.trackCount, currentTime: this.currentTime,
        duration: this.duration, playing: this.playing, isBuffering: this.isBuffering, isLoaded: this.isLoaded,
        playbackRate: this.playbackRate, muted: this.muted, volume: this.volume, loop: this.loop, didJustFinish: false };
    }
    skipTo(index) {
      if (!Number.isInteger(index) || index < 0 || index >= this.trackCount) return;
      const previousIndex = this.currentIndex;
      this.currentIndex = index;
      this.replace(this.items[index]);
      if (index !== previousIndex) this.emit('trackChanged', { previousIndex, currentIndex: index });
    }
    next() { this.skipTo(this.currentIndex + 1 === this.trackCount && this.loop === 'all' ? 0 : this.currentIndex + 1); }
    previous() { this.skipTo(this.currentIndex === 0 && this.loop === 'all' ? this.trackCount - 1 : this.currentIndex - 1); }
    ended() {
      if (this.loop === 'single' && this.duration > 0) this.seekTo(0);
      else if (this.currentIndex + 1 < this.trackCount || (this.loop === 'all' && this.duration > 0)) this.next();
      else super.ended();
    }
    add(source) { this.insert(source, this.trackCount); }
    insert(source, index) {
      if (!Number.isInteger(index) || index < 0 || index > this.trackCount) return;
      this.items.splice(index, 0, source);
      if (this.trackCount === 1) this.skipTo(0);
      else if (index <= this.currentIndex) this.currentIndex++;
      this.notify();
    }
    remove(index) {
      if (!Number.isInteger(index) || index < 0 || index >= this.trackCount) return;
      this.items.splice(index, 1);
      if (!this.trackCount) this.clear();
      else if (index === this.currentIndex) this.skipTo(Math.min(index, this.trackCount - 1));
      else if (index < this.currentIndex) this.currentIndex--;
      this.notify();
    }
    clear() { this.items = []; this.currentIndex = 0; this.replace(null); }
    destroy() { this.release(); }
  }

  class VideoThumbnail extends images.ImageRef {
    constructor(frame, requestedTime) {
      super(pathToFileURL(frame.path).href, frame, frame);
      this.requestedTime = requestedTime;
      this.actualTime = frame.actualTime;
      this.frame = frame;
    }
    release() {
      backend.releaseFrame(this.frame);
      this.frame = null;
      super.release();
    }
  }
  class VideoPlayer extends Player {
    constructor(source) {
      super('video', source, 0);
      Object.assign(this, { preservesPitch: true, staysActiveInBackground: false, allowsExternalPlayback: true,
        isExternalPlaybackActive: false, keepScreenOnWhilePlaying: true, audioMixingMode: 'auto', targetOffsetFromLive: 0,
        showNowPlayingNotification: false, bufferOptions: { preferredForwardBufferDuration: 0, waitsToMinimizeStalling: true }, seekTolerance: { toleranceBefore: 0, toleranceAfter: 0 }, scrubbingModeOptions: { scrubbingModeEnabled: false }, maxResolution: null });
    }
    get audioTrack() { return this._audioTrack ?? null; }
    set audioTrack(track) { this.change('_audioTrack', track, 'audioTrackChange', 'audioTrack'); }
    get subtitleTrack() { return this._subtitleTrack ?? null; }
    set subtitleTrack(track) { this.change('_subtitleTrack', track, 'subtitleTrackChange', 'subtitleTrack'); }
    get bufferedPosition() { return this.isLoaded ? this.duration : -1; }
    get timeUpdateEventInterval() { return this.interval / 1000; }
    set timeUpdateEventInterval(value) { this.interval = Math.max(0, value * 1000); this.schedule(); }
    seekBy(seconds) { this.currentTime += seconds; }
    replay() { this.currentTime = 0; this.play(); }
    async generateThumbnailsAsync(times, options) {
      const info = this.info;
      if (!info || times == null) return [];
      const results = await Promise.allSettled([].concat(times).map(async time => new VideoThumbnail(await backend.frame(info, time, options), time)));
      const failure = results.find(result => result.status === 'rejected');
      if (failure) {
        for (const result of results) if (result.status === 'fulfilled') result.value.release();
        throw failure.reason;
      }
      return results.map(result => result.value);
    }
  }

  function videoProps(n, props, after) {
    mounted.add(n.reactTag);
    const player = players.get(props.player);
    if (!player?.info?.availableVideoTracks.length) return;
    const fps = player.videoTrack?.frameRate || 30;
    const time = Math.floor(player.currentTime * fps) / fps;
    const info = player.info;
    if (player.frame) {
      props.__simcoreImage = player.frame;
      if (views.get(n.reactTag) !== info) {
        views.set(n.reactTag, info);
        after.push(() => rt.dispatch(n, 'topFirstFrameRender', { target: n.reactTag }));
      }
    }
    props.contentFit ||= 'contain';
    if (player.frameTime !== time || player.frameInfo !== info) {
      if (!player.framePending) {
        player.framePending = true;
        backend.frame(info, time).then(frame => {
          if (player.info === info && !player.released) {
            backend.releaseFrame(player.previousFrame);
            player.previousFrame = player.frame;
            player.frameTime = time; player.frameInfo = info; player.frame = frame;
          } else backend.releaseFrame(frame);
        }, e => { if (player.info === info) { player.pause(); player.releaseMedia(); player.state('error', e.message); } })
          .finally(() => { player.framePending = false; if (!player.released) rt.scheduleEmit(); });
      }
    } else if (player.playing && !player.redraw) {
      player.redraw = node.setTimeout(() => { player.redraw = null; if (player.playing && !player.released) rt.scheduleEmit(); }, 1000 / Math.min(30, fps));
    }
  }
  const records = require('./playback-recording.js')(h, permissions, mode);
  const unsupported = name => async () => { throw h.unsupported('ExpoVideo', name, 'expo-video'); };
  function cacheChange(fn) {
    if ([...players.values()].some(p => p.kind === 'video')) throw new Error('Cannot change video cache while there are active players');
    return fn();
  }
  return { videoProps, controls, finish(root) {
    for (const tag of views.keys()) if (!mounted.has(tag)) views.delete(tag);
    mounted.clear(); controls.finish(root);
  }, simulate({ input }) { try { records.simulate(input); } catch (error) { h.log('OneSim: simulate audio: ' + error.message); } }, entries: [
    { name: 'ExpoAudio', package: 'expo-audio', kind: 'expo', status: 'implemented', permissions: ['microphone'], methods: {
      AudioPlayer, AudioPlaylist, AudioRecorder: records.AudioRecorder, AudioStream: records.AudioStream,
      setAudioModeAsync: async options => { Object.assign(mode, options); },
      setIsAudioActiveAsync: async value => {
        active = value;
        if (!active) for (const p of players.values()) if (p.kind !== 'video') {
          if (p.playing) p.backgroundPaused = true;
          p.pause();
        }
      },
      getRecordingPermissionsAsync: async () => permissions.get(), requestRecordingPermissionsAsync: async () => permissions.ask(),
      preload: async source => { const k = key(source); if (!k) return; if (preload.has(k)) return preload.get(k).promise; const loading = load(source); preload.set(k, loading);
        try { await loading.promise; } catch (e) { if (preload.get(k) === loading) preload.delete(k); throw e; } },
      getPreloadedSources: async () => [...preload.keys()], clearPreloadedSource: async source => clearPreload(key(source)),
      clearAllPreloadedSources: async () => { for (const sourceKey of preload.keys()) clearPreload(sourceKey); },
    } },
    { name: 'ExpoVideo', package: 'expo-video', kind: 'expo', status: 'implemented', methods: {
      VideoPlayer, VideoThumbnail, isPictureInPictureSupported: () => false, getCurrentVideoCacheSize: () => backend.cacheSize(),
      clearVideoCacheAsync: async () => cacheChange(() => backend.trimCache(0)), setVideoCacheSizeAsync: async size => cacheChange(() => backend.setCacheLimit(size)),
    }, constants: { ViewPrototypes: { ExpoVideo_VideoView: { ...controls.prototypes, startPictureInPicture: unsupported('startPictureInPicture'), stopPictureInPicture: unsupported('stopPictureInPicture') } } } },
  ], scene(state) {
    for (const p of players.values()) {
      if (state === 'background' && !(p.kind === 'video' ? p.staysActiveInBackground : mode.shouldPlayInBackground) && (p.playing || p.pendingPlay)) {
        if (p.kind !== 'video') p.backgroundPaused = true;
        p.pause();
      } else if (state === 'active' && active && p.backgroundPaused) { p.backgroundPaused = false; p.play(); }
    }
    records.scene(state);
  }, dispose() {
    for (const p of players.values()) p.release();
    for (const sourceKey of preload.keys()) clearPreload(sourceKey);
    records.dispose(); backend.dispose();
  } };
};
