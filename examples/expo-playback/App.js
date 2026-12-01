import React, { useState } from 'react';
import { Pressable, Text, View, useColorScheme } from 'react-native';
import { StatusBar } from 'expo-status-bar';
import { useAudioPlayer, useAudioPlayerStatus } from 'expo-audio';
import { useVideoPlayer, VideoView } from 'expo-video';

const tone = require('./assets/sample-tone.wav');
const motion = require('./assets/sample-motion.mp4');

export default function App() {
  const dark = useColorScheme() === 'dark';
  const ink = dark ? '#ffffff' : '#182237';
  const paper = dark ? '#121826' : '#ffffff';
  const audio = useAudioPlayer(tone);
  const status = useAudioPlayerStatus(audio);
  const video = useVideoPlayer(motion);
  const [frameReady, setFrameReady] = useState(false);
  const [screen, setScreen] = useState('Audio');
  const [fit, setFit] = useState('contain');
  function button(label, act) {
    return <Pressable accessibilityRole="button" accessibilityLabel={label} onPress={act}
      style={{ paddingHorizontal: 14, height: 44, justifyContent: 'center', backgroundColor: dark ? '#293447' : '#e8edf4' }}>
      <Text style={{ fontSize: 16, color: ink }}>{label}</Text>
    </Pressable>;
  }
  return <View style={{ flex: 1, backgroundColor: paper, paddingHorizontal: 24, paddingTop: 96, gap: 18 }}>
    <StatusBar style={dark ? 'light' : 'dark'} />
    <Text style={{ color: ink, fontSize: 28, fontWeight: '600' }}>Playback</Text>
    <View style={{ flexDirection: 'row', gap: 8 }}>
      {button('Audio', () => { video.pause(); setScreen('Audio'); })}
      {button('Video', () => { audio.pause(); setScreen('Video'); })}
    </View>
    {screen === 'Audio' ? <>
      <Text style={{ color: ink, fontSize: 20 }}>Reference tone</Text>
      <Text style={{ color: ink }}>{status.isLoaded ? 'Ready' : 'Loading'} · {status.currentTime.toFixed(1)} / {status.duration.toFixed(1)} s</Text>
      <View style={{ flexDirection: 'row', gap: 8 }}>
        {button('Play', () => audio.play())}{button('Pause', () => audio.pause())}
        {button('Seek 1 s', () => audio.seekTo(1))}
      </View>
    </> : <>
      <Text style={{ color: ink, fontSize: 20 }}>Motion study</Text>
      <VideoView style={{ width: '100%', height: 192, backgroundColor: '#000' }} nativeControls={false}
        player={video} contentFit={fit} onFirstFrameRender={() => setFrameReady(true)} />
      <Text style={{ color: ink }}>{frameReady ? 'Frame ready' : 'Loading'} · {fit}</Text>
      <View style={{ flexDirection: 'row', gap: 8 }}>
        {button('Play', () => video.play())}{button('Pause', () => video.pause())}
        {button('Seek 2 s', () => { video.pause(); video.currentTime = 2; })}
      </View>
      <View style={{ flexDirection: 'row', gap: 8 }}>
        {button('Contain', () => setFit('contain'))}{button('Cover', () => setFit('cover'))}{button('Fill', () => setFit('fill'))}
      </View>
    </>}
  </View>;
}
