// react-native-skia in OneSim (issue #192). One screen per primitive group; each is an iOS reference state
// (tests/fixtures/ios27/rn-skia-ios, `rr_states_skia` in scripts/compare-ios.sh).
import {
  Canvas, Circle, DashPathEffect, DiffRect, Fill, Glyphs, Group, Line, Oval, Path, Points, Rect, RoundedRect, Skia, Text,
  TextPath, matchFont, rect, rrect, useFont, vec,
} from '@shopify/react-native-skia';
import { StatusBar } from 'expo-status-bar';
import { useState } from 'react';
import { Platform, Pressable, Text as RNText, View, useColorScheme } from 'react-native';

const SCREENS = ['Shapes', 'Paths', 'Paint', 'Text'];
const SIZE = 354;

function Shapes({ dark }) {
  const fg = dark ? '#FFFFFF' : '#1C1C1E';
  const points = [vec(24, 300), vec(60, 330), vec(96, 296), vec(132, 334), vec(168, 300)];
  return (
    <Canvas style={{ width: SIZE, height: SIZE }}>
      <Fill color={dark ? '#1C1C1E' : '#F2F2F7'} />
      <Rect x={16} y={16} width={96} height={64} color="#FF3B30" />
      <RoundedRect x={128} y={16} width={96} height={64} r={16} color="#34C759" />
      <Circle cx={290} cy={48} r={34} color="#007AFF" />
      <Oval x={16} y={100} width={150} height={80} color="#FF9500" />
      <DiffRect outer={rrect(rect(184, 100, 154, 80), 20, 20)} inner={rrect(rect(204, 116, 114, 48), 10, 10)} color="#AF52DE" />
      <Line p1={vec(16, 210)} p2={vec(338, 250)} color={fg} style="stroke" strokeWidth={4} />
      <Group color="#FF2D55">
        <Circle cx={60} cy={260} r={14} />
        <Circle cx={100} cy={260} r={14} opacity={0.5} />
      </Group>
      <Points points={points} mode="polygon" color="#5AC8FA" style="stroke" strokeWidth={3} />
      <Points points={points.map((p) => vec(p.x + 170, p.y))} mode="points" color={fg} style="stroke" strokeWidth={10} strokeCap="round" />
    </Canvas>
  );
}

const STAR = 'M 87 10 L 108 64 L 166 66 L 120 101 L 136 157 L 87 124 L 38 157 L 54 101 L 8 66 L 66 64 Z';

function Paths() {
  const arc = Skia.PathBuilder.Make()
    .moveTo(200, 30)
    .cubicTo(240, -10, 330, 40, 300, 100)
    .quadTo(280, 150, 220, 140)
    .addArc(rect(200, 40, 80, 80), 200, 250)
    .build();
  const rings = Skia.PathBuilder.Make()
    .addCircle(90, 260, 70)
    .addCircle(90, 260, 40)
    .setFillType(1) // EvenOdd: a ring
    .build();
  const heart = Skia.Path.MakeFromSVGString('M 260 210 C 260 180 300 180 300 210 C 300 180 340 180 340 210 C 340 240 300 260 300 280 C 300 260 260 240 260 210 Z');
  return (
    <Canvas style={{ width: SIZE, height: SIZE }}>
      <Fill color="#FFFFFF" />
      <Path path={STAR} color="#FFCC00" />
      <Path path={STAR} color="#FF9500" style="stroke" strokeWidth={3} strokeJoin="round" />
      <Path path={arc} color="#007AFF" style="stroke" strokeWidth={6} strokeCap="round" />
      <Path path={arc} color="#34C759" style="stroke" strokeWidth={6} start={0.2} end={0.6} />
      <Path path={rings} color="#AF52DE" />
      <Path path={heart} color="#FF2D55" />
      <Path path={heart} color="#1C1C1E" style="stroke" strokeWidth={2} />
    </Canvas>
  );
}

function Paint() {
  const zigzag = 'M 20 40 L 60 10 L 100 40 L 140 10 L 180 40';
  return (
    <Canvas style={{ width: SIZE, height: SIZE }}>
      <Fill color="#FFFFFF" />
      <Path path={zigzag} color="#1C1C1E" style="stroke" strokeWidth={10} strokeJoin="miter" strokeCap="butt" />
      <Path path={zigzag} color="#FF3B30" style="stroke" strokeWidth={10} strokeJoin="round" strokeCap="round" transform={[{ translateY: 50 }]} />
      <Path path={zigzag} color="#007AFF" style="stroke" strokeWidth={10} strokeJoin="bevel" strokeCap="square" transform={[{ translateY: 100 }]} />
      <Line p1={vec(200, 20)} p2={vec(340, 20)} color="#34C759" style="stroke" strokeWidth={6}>
        <DashPathEffect intervals={[16, 8]} />
      </Line>
      <Circle cx={270} cy={90} r={46} color="#5856D6" style="stroke" strokeWidth={8}>
        <DashPathEffect intervals={[4, 10]} phase={2} />
      </Circle>
      <Group blendMode="multiply">
        <Circle cx={70} cy={230} r={50} color="#00C7BE" />
        <Circle cx={130} cy={230} r={50} color="#FF2D55" />
        <Circle cx={100} cy={280} r={50} color="#FFCC00" />
      </Group>
      <Group transform={[{ rotate: Math.PI / 8 }]} origin={vec(270, 250)} opacity={0.7}>
        <RoundedRect x={220} y={200} width={100} height={100} r={12} color="#FF9500" />
      </Group>
      <Group clip={rrect(rect(220, 300, 110, 40), 20, 20)}>
        <Rect x={200} y={290} width={150} height={60} color="#007AFF" />
        <Circle cx={275} cy={320} r={18} color="#FFFFFF" />
      </Group>
    </Canvas>
  );
}

function Texts() {
  // Android's font manager has no `System` family (that draws nothing there): its sans-serif is Roboto.
  const android = Platform.OS === 'android';
  const title = matchFont({ fontFamily: android ? 'sans-serif' : 'System', fontSize: 30, fontWeight: 'bold' });
  const body = matchFont({ fontFamily: android ? 'sans-serif' : 'System', fontSize: 17 });
  const light = android ? matchFont({ fontFamily: 'sans-serif-light', fontSize: 22 }) : matchFont({ fontSize: 22, fontWeight: '300' });
  const roboto = useFont(require('./assets/Roboto.ttf'), 20);
  const circle = Skia.PathBuilder.Make().addCircle(250, 240, 70).build();
  const glyphs = body.getGlyphIDs('Glyphs').map((id, i) => ({ id, pos: vec(20 + i * 14, 330 + (i % 2) * 6) }));
  return (
    <Canvas style={{ width: SIZE, height: SIZE }}>
      <Fill color="#FFFFFF" />
      <Text x={16} y={44} text="Skia text" font={title} color="#1C1C1E" />
      <Text x={16} y={80} text="The quick brown fox jumps" font={body} color="#3A3A3C" />
      <Text x={16} y={116} text="Light 22 pt" font={light} color="#007AFF" />
      {roboto && <Text x={16} y={156} text="Roboto from a file" font={roboto} color="#FF2D55" />}
      <Circle cx={250} cy={240} r={70} color="#E5E5EA" style="stroke" strokeWidth={1} />
      <TextPath path={circle} text="Text along a circular path" font={body} color="#34C759" />
      <Glyphs font={body} glyphs={glyphs} color="#AF52DE" />
    </Canvas>
  );
}

const BODIES = { Shapes, Paths, Paint, Text: Texts };

export default function App() {
  const dark = useColorScheme() === 'dark';
  const [screen, setScreen] = useState('Shapes');
  const Body = BODIES[screen];
  return (
    <View style={{ flex: 1, backgroundColor: dark ? '#000000' : '#FFFFFF', paddingTop: 72, alignItems: 'center' }}>
      <StatusBar style={dark ? 'light' : 'dark'} />
      <View style={{ flexDirection: 'row', gap: 8, marginBottom: 16 }}>
        {SCREENS.map((s) => (
          <Pressable key={s} onPress={() => setScreen(s)}
            style={{ paddingHorizontal: 14, paddingVertical: 8, borderRadius: 16, backgroundColor: s === screen ? '#007AFF' : dark ? '#2C2C2E' : '#E5E5EA' }}>
            <RNText style={{ fontSize: 15, color: s === screen ? '#FFFFFF' : dark ? '#FFFFFF' : '#1C1C1E' }}>{s}</RNText>
          </Pressable>
        ))}
      </View>
      <Body dark={dark} />
    </View>
  );
}
