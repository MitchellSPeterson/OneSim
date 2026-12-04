// Alternate Metro entry for the guest integration suite. Exercises the public SDK wrappers.
import React, { useEffect, useRef, useState } from 'react';
import { Text, View } from 'react-native';
import { registerRootComponent } from 'expo';
import { createAudioPlayer, createAudioPlaylist, getPreloadedSources, preload, RecordingPresets,
  requestRecordingPermissionsAsync, setAudioModeAsync, useAudioRecorder, useAudioStream } from 'expo-audio';
import { clearVideoCacheAsync, useVideoPlayer, VideoView } from 'expo-video';

const tone = require('./assets/sample-tone.wav');
const videoAsset = require('./assets/sample-motion.mp4');
const check = (ok, detail) => { if (!ok) throw Error(detail); };
const delay = ms => new Promise(done => setTimeout(done, ms));

function Verify() {
  const [result, setResult] = useState('Checking');
  const recorder = useAudioRecorder(RecordingPresets.HIGH_QUALITY);
  const received = useRef(0);
  const { stream } = useAudioStream({ encoding: 'int16', channels: 2, onBuffer: b => { received.current += b.data.byteLength; } });
  const video = useVideoPlayer(null);
  const view = useRef(null);
  useEffect(() => {
    async function verify() {
      await preload(tone);
      check((await getPreloadedSources()).length === 1, 'preload');
      const p = createAudioPlayer(tone);
      check((await getPreloadedSources()).length === 0, 'consume preload');
      await p.seekTo(1); p.remove();
      const queue = createAudioPlaylist({ sources: [tone, tone], loop: 'all' });
      queue.next(); check(queue.currentIndex === 1, 'playlist next');
      queue.next(); check(queue.currentIndex === 0, 'playlist wrap'); queue.destroy();
      check((await requestRecordingPermissionsAsync()).granted, 'microphone');
      await setAudioModeAsync({ allowsRecording: true });
      await recorder.prepareToRecordAsync(); recorder.record(); await delay(200); await recorder.stop();
      const recorded = createAudioPlayer(recorder.uri);
      if (!recorded.isLoaded) await new Promise((resolve, reject) => {
        const sub = recorded.addListener('playbackStatusUpdate', status => {
          if (status.isLoaded || status.error) { sub.remove(); status.error ? reject(Error(status.error)) : resolve(); }
        });
      });
      check(recorded.duration > 0, 'encoded recording duration'); recorded.remove();
      await stream.start(); await stream.startFileRecordingAsync(); await delay(160);
      const output = await stream.stopFileRecordingAsync(); stream.stop();
      check(received.current > 0 && output.channels === 2 && output.size > 44, 'stream file');
      await video.replaceAsync(videoAsset);
      const thumbs = await video.generateThumbnailsAsync([0, 2, 2], { maxWidth: 48 });
      check(thumbs.length === 3 && thumbs.every(t => t.width === 48 && t.height === 27), 'thumbnails');
      thumbs.forEach(t => t.release());
      await view.current.enterFullscreen(); await delay(100); await view.current.exitFullscreen();
      const blocked = await clearVideoCacheAsync().then(() => false, () => true);
      check(blocked, 'cache while player is active');
      setResult('Playback checks passed');
    }
    verify().catch(e => setResult('Playback checks failed ' + e.message));
  }, []);
  return <View><VideoView ref={view} player={video} style={{ width: 160, height: 90 }} /><Text>{result}</Text></View>;
}
registerRootComponent(Verify);
