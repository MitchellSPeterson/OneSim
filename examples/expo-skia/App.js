// react-native-skia in OneSim (issue #192). One screen per primitive group; each is an iOS reference state
// (tests/fixtures/ios27/rn-skia-ios, `rr_states_skia` in scripts/compare-ios.sh).
import {
  BackdropBlur, BackdropFilter, Blend, Blur, BlurMask, Canvas, Circle, ColorMatrix, CornerPathEffect, DashPathEffect, DiffRect,
  DiscretePathEffect, DisplacementMap, Fill, FractalNoise, Glyphs, Group, Image, ImageSVG, ImageShader, Line, LinearGradient,
  Morphology, Offset, Oval, Paragraph, Path, Points, RadialGradient, Rect, RoundedRect, Shader, Shadow, Skia,
  SumPathEffect, SweepGradient, Text, TextAlign, TextPath, Turbulence, TwoPointConicalGradient, matchFont, rect, rrect,
  useCanvasRef, useFont, useFonts, useImage, vec,
} from '@shopify/react-native-skia';
import { StatusBar } from 'expo-status-bar';
import { useEffect, useMemo, useState } from 'react';
import { Platform, Pressable, Text as RNText, View, useColorScheme } from 'react-native';

const SCREENS = [['Shapes', 'Paths', 'Paint', 'Text'], ['Images', 'Gradients', 'Shaders', 'Filters'], ['Effects', 'Paragraph', 'SVG', 'Snapshot']];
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


// ---- Milestone 2: images, shaders, filters, paragraphs, SVG, snapshots ----

// The system font on both platforms: Android's font manager has no `System` family (see Texts).
const sysFont = (style) => matchFont({ fontFamily: Platform.OS === 'android' ? 'sans-serif' : 'System', ...style });

function Images() {
  const photo = useImage(require('./assets/photo.png'));
  if (!photo) return <View style={{ width: SIZE, height: SIZE }} />;
  return (
    <Canvas style={{ width: SIZE, height: SIZE }}>
      <Fill color="#FFFFFF" />
      <Image image={photo} x={8} y={8} width={160} height={100} fit="fill" />
      <Image image={photo} x={186} y={8} width={160} height={100} fit="contain" />
      <Rect x={186} y={8} width={160} height={100} color="#C7C7CC" style="stroke" strokeWidth={1} />
      <Image image={photo} x={8} y={120} width={100} height={100} fit="cover" />
      <Image image={photo} x={120} y={120} width={100} height={100} fit="none" />
      <Group clip={rrect(rect(232, 120, 114, 100), 50, 50)}>
        <Image image={photo} x={232} y={120} width={114} height={100} fit="cover" />
      </Group>
      <Circle cx={60} cy={290} r={52}>
        <ImageShader image={photo} fit="cover" rect={rect(8, 238, 104, 104)} />
      </Circle>
      <RoundedRect x={130} y={240} width={216} height={100} r={16}>
        <ImageShader image={photo} tx="repeat" ty="mirror" transform={[{ scale: 0.25 }]} />
      </RoundedRect>
    </Canvas>
  );
}

function Gradients() {
  return (
    <Canvas style={{ width: SIZE, height: SIZE }}>
      <Fill color="#FFFFFF" />
      <Rect x={8} y={8} width={164} height={164}>
        <LinearGradient start={vec(8, 8)} end={vec(172, 172)} colors={['#FF2D55', '#FFCC00', '#34C759']} positions={[0, 0.4, 1]} />
      </Rect>
      <Circle cx={264} cy={90} r={82}>
        <RadialGradient c={vec(240, 70)} r={90} colors={['#FFFFFF', '#5AC8FA', '#007AFF']} />
      </Circle>
      <Rect x={8} y={182} width={164} height={164}>
        <SweepGradient c={vec(90, 264)} colors={['#FF3B30', '#FFCC00', '#34C759', '#007AFF', '#AF52DE', '#FF3B30']} />
      </Rect>
      <Rect x={182} y={182} width={164} height={164}>
        <TwoPointConicalGradient start={vec(230, 230)} startR={10} end={vec(264, 264)} endR={82} colors={['#FF9500', '#5856D6']} />
      </Rect>
      <Rect x={182} y={182} width={164} height={40}>
        <LinearGradient start={vec(182, 0)} end={vec(222, 0)} colors={['#00000000', '#000000AA']} mode="mirror" />
      </Rect>
    </Canvas>
  );
}

const SKSL = Skia.RuntimeEffect.Make(`
uniform float2 size;
uniform float4 tint;
half4 main(float2 p) {
  float2 uv = p / size;
  float d = distance(uv, float2(0.5));
  float rings = 0.5 + 0.5 * sin(d * 60.0);
  return half4(mix(float3(uv, 1.0 - uv.x), tint.rgb, rings * 0.6), 1.0);
}`);

function Shaders() {
  return (
    <Canvas style={{ width: SIZE, height: SIZE }}>
      <Fill color="#FFFFFF" />
      <Rect x={8} y={8} width={338} height={160}>
        <Shader source={SKSL} uniforms={{ size: vec(338, 160), tint: [1, 0.2, 0.4, 1] }} />
      </Rect>
      <Rect x={8} y={180} width={164} height={164}>
        <FractalNoise freqX={0.04} freqY={0.04} octaves={4} seed={2} />
      </Rect>
      <Rect x={182} y={180} width={164} height={164}>
        <Turbulence freqX={0.05} freqY={0.05} octaves={2} seed={7} />
      </Rect>
      <Circle cx={264} cy={262} r={50}>
        <Blend mode="multiply">
          <RadialGradient c={vec(264, 262)} r={50} colors={['#FFCC00', '#FF3B30']} />
          <Turbulence freqX={0.08} freqY={0.08} octaves={2} seed={1} />
        </Blend>
      </Circle>
    </Canvas>
  );
}

const GRAYSCALE = [0.2126, 0.7152, 0.0722, 0, 0, 0.2126, 0.7152, 0.0722, 0, 0, 0.2126, 0.7152, 0.0722, 0, 0, 0, 0, 0, 1, 0];

function Filters() {
  const photo = useImage(require('./assets/photo.png'));
  if (!photo) return <View style={{ width: SIZE, height: SIZE }} />;
  return (
    <Canvas style={{ width: SIZE, height: SIZE }}>
      <Fill color="#F2F2F7" />
      <Image image={photo} x={8} y={8} width={164} height={110} fit="cover">
        <Blur blur={4} />
      </Image>
      <Image image={photo} x={182} y={8} width={164} height={110} fit="cover">
        <ColorMatrix matrix={GRAYSCALE} />
      </Image>
      <RoundedRect x={20} y={136} width={140} height={70} r={14} color="#FFFFFF">
        <Shadow dx={6} dy={6} blur={8} color="#00000066" />
        <Shadow dx={-4} dy={-4} blur={6} color="#007AFF55" />
      </RoundedRect>
      <RoundedRect x={196} y={136} width={140} height={70} r={14} color="#E5E5EA">
        <Shadow dx={4} dy={4} blur={6} color="#00000066" inner />
      </RoundedRect>
      <Circle cx={60} cy={270} r={34} color="#FF2D55">
        <BlurMask blur={10} style="normal" />
      </Circle>
      <Circle cx={150} cy={270} r={34} color="#5856D6">
        <BlurMask blur={10} style="outer" />
      </Circle>
      <Text x={196} y={250} text="Dilate" font={sysFont({ fontSize: 22 })} color="#1C1C1E">
        <Morphology radius={1} />
      </Text>
      <Text x={196} y={290} text="Offset" font={sysFont({ fontSize: 22 })} color="#34C759">
        <Offset x={6} y={4} />
      </Text>
      <Rect x={270} y={232} width={76} height={76} color="#FF9500">
        <DisplacementMap channelX="r" channelY="a" scale={20}>
          <Turbulence freqX={0.05} freqY={0.05} octaves={2} />
        </DisplacementMap>
      </Rect>
      <Image image={photo} x={8} y={316} width={338} height={34} fit="cover" />
      <BackdropBlur blur={6} clip={rect(8, 316, 169, 34)} />
      <BackdropFilter clip={rect(177, 316, 169, 34)} filter={<ColorMatrix matrix={GRAYSCALE} />} />
    </Canvas>
  );
}

function Effects() {
  // The imperative API: filters and path effects the declarative components do not cover.
  const shadowA = Skia.ImageFilter.MakeDropShadow(6, 6, 2, 2, Skia.Color('#FF3B3099'), null);
  const shadowB = Skia.ImageFilter.MakeDropShadow(-6, 6, 2, 2, Skia.Color('#007AFF99'), null);
  const merged = Skia.Paint();
  merged.setImageFilter(Skia.ImageFilter.MakeMerge([shadowA, shadowB, null]));
  const tiled = Skia.Paint();
  tiled.setImageFilter(Skia.ImageFilter.MakeTile(rect(200, 10, 40, 40), rect(190, 0, 150, 90), null));
  const lit = Skia.Paint();
  lit.setImageFilter(Skia.ImageFilter.MakeDistantLitDiffuse({ x: -1, y: -1, z: 1 }, Skia.Color('#FFFFFF'), 3, 1, null));
  const sharp = Skia.Paint();
  sharp.setImageFilter(Skia.ImageFilter.MakeMatrixConvolution(3, 3, [0, -1, 0, -1, 5, -1, 0, -1, 0], 1, 0, 1, 1, 0, false, null));
  const text = Skia.Path.MakeFromText('Path', 196, 300, sysFont({ fontSize: 48, fontWeight: 'bold' }));
  const wave = 'M 20 150 L 80 120 L 140 150 L 180 120';
  return (
    <Canvas style={{ width: SIZE, height: SIZE }}>
      <Fill color="#FFFFFF" />
      <Group layer={merged}>
        <RoundedRect x={20} y={20} width={130} height={70} r={12} color="#FFCC00" />
      </Group>
      <Group layer={tiled}>
        <Circle cx={220} cy={30} r={16} color="#34C759" />
        <Rect x={200} y={10} width={40} height={40} color="#34C75933" />
      </Group>
      <Path path={wave} color="#5856D6" style="stroke" strokeWidth={6}>
        <SumPathEffect>
          <DashPathEffect intervals={[12, 6]} />
          <DiscretePathEffect length={8} deviation={4} seed={3} />
        </SumPathEffect>
      </Path>
      <Path path={wave} color="#FF9500" style="stroke" strokeWidth={6} transform={[{ translateY: 50 }]}>
        <CornerPathEffect r={20} />
      </Path>
      <Group clip={rect(214, 104, 112, 112)}>
        <Group layer={lit}>
          <Circle cx={270} cy={160} r={50} color="#8E8E93" />
        </Group>
      </Group>
      <Group layer={sharp}>
        <Text x={20} y={270} text="Sharpened" font={sysFont({ fontSize: 26 })} color="#1C1C1E" />
      </Group>
      {text && <Path path={text} color="#FF2D55" style="stroke" strokeWidth={2} />}
    </Canvas>
  );
}

function Paragraphs() {
  const fonts = useFonts({ Roboto: [require('./assets/Roboto.ttf')] });
  const system = useMemo(() => {
    const p = Skia.ParagraphBuilder.Make({ textAlign: TextAlign.Left })
      .pushStyle({ color: Skia.Color('#1C1C1E'), fontSize: 20 })
      .addText('System paragraph with ')
      .pushStyle({ color: Skia.Color('#FF3B30'), fontSize: 20, fontStyle: { weight: 700 } })
      .addText('bold red')
      .pop()
      .addText(' and wrapping across several lines of text.')
      .build();
    p.layout(330);
    return p;
  }, []);
  const custom = useMemo(() => {
    if (!fonts) return null;
    const p = Skia.ParagraphBuilder.Make({ textAlign: TextAlign.Center }, fonts)
      .pushStyle({ color: Skia.Color('#007AFF'), fontFamilies: ['Roboto'], fontSize: 24 })
      .addText('Roboto, centred, from useFonts')
      .build();
    p.layout(330);
    return p;
  }, [fonts]);
  return (
    <Canvas style={{ width: SIZE, height: SIZE }}>
      <Fill color="#FFFFFF" />
      <Paragraph paragraph={system} x={12} y={12} width={330} />
      <Rect x={12} y={12} width={330} height={system.getHeight()} color="#007AFF" style="stroke" strokeWidth={1} />
      {custom && <Paragraph paragraph={custom} x={12} y={180} width={330} />}
    </Canvas>
  );
}

const SVG_SOURCE = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 120 120" width="120" height="120">
  <defs>
    <linearGradient id="g" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0" stop-color="#FF2D55"/><stop offset="1" stop-color="#5856D6"/>
    </linearGradient>
  </defs>
  <rect x="6" y="6" width="108" height="108" rx="20" fill="url(#g)"/>
  <circle cx="60" cy="60" r="30" fill="#FFFFFF" fill-opacity="0.85"/>
  <path d="M 45 62 L 56 73 L 78 48" fill="none" stroke="#34C759" stroke-width="8" stroke-linecap="round" stroke-linejoin="round"/>
  <g transform="rotate(45 60 60)" opacity="0.5"><rect x="56" y="0" width="8" height="120" fill="#FFCC00"/></g>
</svg>`;
const SVG = Skia.SVG.MakeFromString(SVG_SOURCE);

function Svgs() {
  return (
    <Canvas style={{ width: SIZE, height: SIZE }}>
      <Fill color="#FFFFFF" />
      <ImageSVG svg={SVG} x={8} y={8} width={120} height={120} />
      <ImageSVG svg={SVG} x={140} y={8} width={206} height={206} />
      <ImageSVG svg={SVG} x={8} y={226} width={200} height={120} />
      <Group transform={[{ rotate: -0.3 }]} origin={vec(280, 290)} opacity={0.6}>
        <ImageSVG svg={SVG} x={230} y={240} width={100} height={100} />
      </Group>
    </Canvas>
  );
}

function Snapshot() {
  const ref = useCanvasRef();
  const [shot, setShot] = useState(null);
  useEffect(() => {
    const t = setTimeout(() => setShot(ref.current?.makeImageSnapshot(rect(0, 0, 177, 120)) ?? null), 1000);
    return () => clearTimeout(t);
  }, [ref]);
  return (
    <View style={{ width: SIZE, height: SIZE }}>
      <Canvas ref={ref} style={{ width: SIZE, height: 160 }}>
        <Fill color="#FFFFFF" />
        <Circle cx={60} cy={60} r={50} color="#FF9500" />
        <Rect x={100} y={30} width={120} height={80} color="#5856D6" />
      </Canvas>
      <Canvas style={{ width: SIZE, height: 194 }}>
        <Fill color="#F2F2F7" />
        {shot && <Image image={shot} x={8} y={8} width={177} height={120} fit="contain" />}
        {shot && <Image image={shot} x={200} y={8} width={146} height={178} fit="cover" />}
      </Canvas>
    </View>
  );
}

const BODIES = {
  Shapes, Paths, Paint, Text: Texts, Images, Gradients, Shaders, Filters, Effects, Paragraph: Paragraphs, SVG: Svgs, Snapshot,
};

export default function App() {
  const dark = useColorScheme() === 'dark';
  const [screen, setScreen] = useState('Shapes');
  const Body = BODIES[screen];
  return (
    <View style={{ flex: 1, backgroundColor: dark ? '#000000' : '#FFFFFF', paddingTop: 72, alignItems: 'center' }}>
      <StatusBar style={dark ? 'light' : 'dark'} />
      <View style={{ gap: 8, marginBottom: 16, alignItems: 'center' }}>
        {SCREENS.map((row) => (
          <View key={row[0]} style={{ flexDirection: 'row', gap: 8 }}>
            {row.map((s) => (
              <Pressable key={s} onPress={() => setScreen(s)}
                style={{ paddingHorizontal: 14, paddingVertical: 8, borderRadius: 16, backgroundColor: s === screen ? '#007AFF' : dark ? '#2C2C2E' : '#E5E5EA' }}>
                <RNText style={{ fontSize: 15, color: s === screen ? '#FFFFFF' : dark ? '#FFFFFF' : '#1C1C1E' }}>{s}</RNText>
              </Pressable>
            ))}
          </View>
        ))}
      </View>
      <Body dark={dark} />
    </View>
  );
}
