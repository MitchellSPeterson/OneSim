// react-native-skia in OneSim (issue #192). One screen per primitive group; each is an iOS reference state
// (tests/fixtures/ios27/rn-skia-ios, `rr_states_skia` in scripts/compare-ios.sh).
import {
  BackdropBlur, BackdropFilter, Blend, Blur, BlurMask, Canvas, Circle, ColorMatrix, CornerPathEffect, DashPathEffect, DiffRect,
  DiscretePathEffect, DisplacementMap, Fill, FractalNoise, Glyphs, Group, Image, ImageSVG, ImageShader, Line, LinearGradient,
  Morphology, Offset, Oval, Paragraph, Path, Points, RadialGradient, Rect, RoundedRect, Shader, Shadow, Skia,
  SumPathEffect, SweepGradient, Text, TextAlign, TextPath, Turbulence, TwoPointConicalGradient, matchFont, rect, rrect,
  Atlas, Patch, Picture, Skottie, Vertices, createPicture, makeImageFromView, useRSXformBuffer, interpolateColors, useAnimatedImageValue, useCanvasRef, useClock, useFont, useFonts, useImage,
  useImageAsTexture, usePathInterpolation, usePathValue, usePictureAsTexture, usePointBuffer, useVectorInterpolation, vec,
} from '@shopify/react-native-skia';
import { Gesture, GestureDetector, GestureHandlerRootView } from 'react-native-gesture-handler';
import { Easing, useDerivedValue, useSharedValue, withTiming } from 'react-native-reanimated';
import { StatusBar } from 'expo-status-bar';
import { useEffect, useMemo, useRef, useState } from 'react';
import { Platform, Pressable, Text as RNText, View, useColorScheme } from 'react-native';

const SCREENS = [
  ['Shapes', 'Paths', 'Paint', 'Text'], ['Images', 'Gradients', 'Shaders', 'Filters'], ['Effects', 'Paragraph', 'SVG', 'Snapshot'],
  ['Timing', 'Clock', 'Gesture', 'Textures'], ['Atlas', 'Vertices', 'Skottie', 'ViewShot'],
];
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

// Reanimated-driven values. Every animation settles on a fixed end state (the reference); OneSim also checks the frames
// on the way there (`--wait`).
const STAR_PATH = Skia.Path.MakeFromSVGString('M 60 8 L 74 44 L 112 46 L 82 70 L 92 108 L 60 86 L 28 108 L 38 70 L 8 46 L 46 44 Z');
const SQUARE = Skia.Path.MakeFromSVGString('M 20 20 L 100 20 L 100 100 L 20 100 Z');
const DIAMOND = Skia.Path.MakeFromSVGString('M 60 10 L 110 60 L 60 110 L 10 60 Z');
// SQUARE turned 22.5° about its centre (paths are immutable: a new one from its points).
const TILTED = Skia.Path.MakeFromSVGString([[20, 20], [100, 20], [100, 100], [20, 100]].map(([x, y], i) => {
  const a = Math.PI / 8, dx = x - 60, dy = y - 60;
  return `${i ? 'L' : 'M'} ${60 + dx * Math.cos(a) - dy * Math.sin(a)} ${60 + dx * Math.sin(a) + dy * Math.cos(a)}`;
}).join(' ') + ' Z');
const PROGRESS = Skia.RuntimeEffect.Make(`
uniform float progress;
uniform float2 size;
half4 main(float2 p) {
  float2 uv = p / size;
  float edge = smoothstep(progress - 0.02, progress + 0.02, uv.x);
  return half4(mix(half3(0.2, 0.78, 0.35), half3(0.9, 0.9, 0.92), edge), 1.0);
}`);

function Timing() {
  const font = sysFont({ fontSize: 22, fontWeight: '600' });
  const p = useSharedValue(0);
  useEffect(() => { p.value = withTiming(1, { duration: 600, easing: Easing.out(Easing.cubic) }); }, [p]);
  const cx = useDerivedValue(() => 40 + p.value * 220);
  const r = useDerivedValue(() => 18 + p.value * 18);
  const color = useDerivedValue(() => interpolateColors(p.value, [0, 1], ['#FF3B30', '#007AFF']));
  const transform = useDerivedValue(() => [{ rotate: (p.value * Math.PI) / 4 }]);
  const blur = useDerivedValue(() => p.value * 6);
  const opacity = useDerivedValue(() => 0.2 + 0.8 * p.value);
  const label = useDerivedValue(() => `${Math.round(p.value * 100)}%`);
  const strokeWidth = useDerivedValue(() => 2 + p.value * 8);
  return (
    <Canvas style={{ width: SIZE, height: SIZE }}>
      <Fill color="#FFFFFF" />
      <Circle cx={cx} cy={50} r={r} color={color} />
      <Group transform={[{ translate: [16, 100] }]}>
        <Path path={STAR_PATH} style="stroke" strokeWidth={strokeWidth} strokeJoin="round" color="#FF9500" end={p} />
      </Group>
      <Group origin={vec(230, 160)} transform={transform}>
        <RoundedRect x={190} y={120} width={80} height={80} r={12} color="#AF52DE" />
      </Group>
      <Group opacity={opacity}>
        <Rect x={16} y={250} width={150} height={80} color="#34C759">
          <Blur blur={blur} />
        </Rect>
      </Group>
      {font && <Text x={200} y={300} text={label} font={font} color="#1C1C1E" />}
    </Canvas>
  );
}

function Clock() {
  const clock = useClock();
  const t = useDerivedValue(() => Math.min(clock.value, 1200) / 1200);
  const morph = usePathInterpolation(t, [0, 0.5, 1], [SQUARE, DIAMOND, TILTED]);
  const pos = useVectorInterpolation(t, [0, 1], [vec(40, 260), vec(300, 300)]);
  const cx = useDerivedValue(() => pos.value.x);
  const cy = useDerivedValue(() => pos.value.y);
  const uniforms = useDerivedValue(() => ({ progress: t.value * 0.7, size: [322, 60] }));
  const transform = useDerivedValue(() => [{ rotate: t.value * Math.PI * 1.5 }]);
  const wave = usePathValue((path) => {
    'worklet';
    for (let i = 0; i <= 40; i++) {
      const x = 180 + i * 4;
      const y = 80 + Math.sin(i / 4 + t.value * Math.PI * 2) * 30 * t.value;
      if (i === 0) path.moveTo(x, y); else path.lineTo(x, y);
    }
  });
  // Skia.Point is a read-only host object on the device: these assignments change nothing and every point stays at
  // (0, 0), the small dot at the canvas origin (measured on iOS 27.2).
  const dots = usePointBuffer(8, (point, i) => {
    'worklet';
    point.x = 40 + i * 38;
    point.y = 200 - Math.sin((i / 7) * Math.PI) * 30 * t.value;
  });
  return (
    <Canvas style={{ width: SIZE, height: SIZE }}>
      <Fill color="#FFFFFF" />
      <Group transform={[{ translate: [16, 16] }]}>
        <Path path={morph} color="#5856D6" />
      </Group>
      <Path path={wave} style="stroke" strokeWidth={4} color="#FF2D55" />
      <Points points={dots} mode="polygon" color="#34C759" style="stroke" strokeWidth={3} />
      <Points points={dots} mode="points" color="#1C1C1E" style="stroke" strokeWidth={10} strokeCap="round" />
      <Group origin={vec(300, 150)} transform={transform}>
        <Rect x={280} y={130} width={40} height={40} color="#FF9500" />
      </Group>
      <Group transform={[{ translate: [16, 280] }]}>
        <Rect x={0} y={0} width={322} height={60}>
          <Shader source={PROGRESS} uniforms={uniforms} />
        </Rect>
      </Group>
      <Circle cx={cx} cy={cy} r={20} color="#007AFF" />
    </Canvas>
  );
}

function Gestures() {
  const x = useSharedValue(177), y = useSharedValue(177), start = useSharedValue([177, 177]);
  const on = useSharedValue(0);
  const pan = Gesture.Pan()
    .onStart(() => { start.value = [x.value, y.value]; })
    .onUpdate((e) => { x.value = start.value[0] + e.translationX; y.value = start.value[1] + e.translationY; });
  // A tap moves the circle there and toggles its colour (the reference state: taps land exactly, drags don't).
  const tap = Gesture.Tap().onEnd((e) => {
    x.value = withTiming(e.x, { duration: 300 });
    y.value = withTiming(e.y, { duration: 300 });
    on.value = withTiming(on.value ? 0 : 1, { duration: 200 });
  });
  const color = useDerivedValue(() => interpolateColors(on.value, [0, 1], ['#007AFF', '#FF2D55']));
  const line = useDerivedValue(() => Skia.PathBuilder.Make().moveTo(177, 177).lineTo(x.value, y.value).build());
  return (
    <GestureDetector gesture={Gesture.Exclusive(pan, tap)}>
      <Canvas style={{ width: SIZE, height: SIZE }}>
        <Fill color="#F2F2F7" />
        <Circle cx={177} cy={177} r={6} color="#8E8E93" />
        <Path path={line} style="stroke" strokeWidth={3} color="#8E8E93" />
        <Circle cx={x} cy={y} r={36} color={color} />
      </Canvas>
    </GestureDetector>
  );
}

function Textures() {
  const paused = useSharedValue(true);
  const once = useAnimatedImageValue(require('./assets/spinner.gif'));
  const first = useAnimatedImageValue(require('./assets/spinner.gif'), paused);
  const photo = useImageAsTexture(require('./assets/photo.png'));
  const badge = usePictureAsTexture(
    createPicture((c) => {
      const p = Skia.Paint();
      p.setColor(Skia.Color('#FF9500'));
      c.drawCircle(40, 40, 36, p);
      p.setColor(Skia.Color('#FFFFFF'));
      c.drawRect(Skia.XYWHRect(22, 34, 36, 12), p);
    }),
    { width: 80, height: 80 },
  );
  const picture = useDerivedValue(() => createPicture((c) => {
    const p = Skia.Paint();
    p.setColor(Skia.Color('#5856D6'));
    c.drawRRect(Skia.RRectXY(Skia.XYWHRect(0, 0, 120, 60), 12, 12), p);
  }));
  return (
    <Canvas style={{ width: SIZE, height: SIZE }}>
      <Fill color="#FFFFFF" />
      <Image image={once} x={16} y={16} width={120} height={120} />
      <Image image={first} x={150} y={16} width={120} height={120} />
      <Image image={photo} x={16} y={150} width={200} height={150} fit="cover" />
      <Image image={badge} x={240} y={160} width={80} height={80} />
      <Group transform={[{ translate: [220, 260] }]}>
        <Picture picture={picture} />
      </Group>
    </Canvas>
  );
}

// Atlas, Vertices, Patch, Skottie and makeImageFromView.
const SPRITES = [rect(0, 0, 80, 80), rect(80, 0, 80, 80), rect(0, 80, 80, 80), rect(80, 80, 80, 80)];
function Atlases() {
  const photo = useImage(require('./assets/photo.png'));
  // A sprite sheet drawn offscreen: four coloured tiles of 80 x 80.
  const sheet = useMemo(() => {
    const surface = Skia.Surface.MakeOffscreen(160, 160) ?? Skia.Surface.Make(160, 160);
    const c = surface.getCanvas();
    const paint = Skia.Paint();
    ['#FF3B30', '#34C759', '#007AFF', '#FF9500'].forEach((color, i) => {
      paint.setColor(Skia.Color(color));
      c.drawRRect(rrect(rect((i % 2) * 80 + 6, Math.floor(i / 2) * 80 + 6, 68, 68), 14, 14), paint);
    });
    surface.flush();
    // An offscreen surface's image lives on its GPU context: copy it to the CPU to draw it on the canvas's own.
    return surface.makeImageSnapshot().makeNonTextureImage();
  }, []);
  const transforms = SPRITES.map((_, i) => Skia.RSXform(Math.cos(i * 0.3) * 0.8, Math.sin(i * 0.3) * 0.8, 16 + i * 84, 20));
  const p = useSharedValue(0);
  useEffect(() => { p.value = withTiming(1, { duration: 600 }); }, [p]);
  const moving = useRSXformBuffer(6, (val, i) => {
    'worklet';
    val.set(Math.cos(p.value * i * 0.5), Math.sin(p.value * i * 0.5), 20 + i * 54, 230);
  });
  const tiles = [0, 1, 2, 3, 0, 1].map((i) => SPRITES[i]).map((r) => rect(r.x, r.y, 40, 40));
  return (
    <Canvas style={{ width: SIZE, height: SIZE }}>
      <Fill color="#FFFFFF" />
      <Atlas image={sheet} sprites={SPRITES} transforms={transforms} />
      {photo && <Atlas image={photo} sprites={[rect(0, 0, 120, 120), rect(120, 0, 120, 120)]}
        transforms={[Skia.RSXform(0.6, 0, 16, 130), Skia.RSXform(0, 0.6, 250, 130)]}
        colors={[Skia.Color('#FF2D55'), Skia.Color('#5856D6')]} colorBlendMode="modulate" />}
      <Atlas image={sheet} sprites={tiles} transforms={moving} />
    </Canvas>
  );
}

function Meshes() {
  const photo = useImage(require('./assets/photo.png'));
  const fan = [vec(90, 20), vec(160, 60), vec(160, 140), vec(90, 180), vec(20, 140), vec(20, 60)];
  return (
    <Canvas style={{ width: SIZE, height: SIZE }}>
      <Fill color="#FFFFFF" />
      <Vertices vertices={[vec(10, 10), vec(150, 30), vec(40, 160)]} colors={['#FF3B30', '#34C759', '#007AFF']} mode="triangles" />
      <Vertices vertices={[vec(180, 10), vec(340, 10), vec(180, 45), vec(340, 45), vec(180, 80), vec(340, 80)]}
        colors={['#FF9500', '#FF2D55', '#5856D6', '#AF52DE', '#34C759', '#007AFF']} mode="triangleStrip" />
      <Group transform={[{ translate: [0, 170] }]}>
        <Vertices vertices={fan} colors={['#FFCC00', '#FF9500', '#FF3B30', '#FF2D55', '#AF52DE', '#5856D6']}
          indices={[0, 1, 2, 0, 2, 3, 0, 3, 4, 0, 4, 5]} mode="triangles" />
      </Group>
      {photo && (
        <Vertices vertices={[vec(190, 190), vec(340, 200), vec(200, 340)]} textures={[vec(0, 0), vec(240, 0), vec(0, 240)]} mode="triangles">
          <ImageShader image={photo} />
        </Vertices>
      )}
      <Patch
        patch={[
          { pos: vec(185, 95), c1: vec(240, 80), c2: vec(180, 130) },
          { pos: vec(340, 95), c1: vec(340, 120), c2: vec(290, 80) },
          { pos: vec(340, 175), c1: vec(300, 190), c2: vec(345, 150) },
          { pos: vec(185, 175), c1: vec(180, 140), c2: vec(240, 160) },
        ]}
        colors={['#FF3B30', '#34C759', '#007AFF', '#FFCC00']}
      />
    </Canvas>
  );
}

const SHAPES_JSON = JSON.stringify(require('./assets/shapes.json'));
const ANIMATION = Skia.Skottie.Make(SHAPES_JSON);
function Skotties() {
  const clock = useClock();
  const frame = useDerivedValue(() => Math.min(clock.value / 1000 * 30, 59));
  return (
    <Canvas style={{ width: SIZE, height: SIZE }}>
      <Fill color="#FFFFFF" />
      {[0, 30, 59].map((f, i) => (
        <Group key={f} transform={[{ translate: [8 + i * 116, 8] }, { scale: 0.7 }]}>
          <Skottie animation={ANIMATION} frame={f} />
        </Group>
      ))}
      <Group transform={[{ translate: [97, 150] }, { scale: 1.2 }]}>
        <Skottie animation={ANIMATION} frame={frame} />
      </Group>
    </Canvas>
  );
}

function ViewShots() {
  const ref = useRef(null);
  const [shot, setShot] = useState(null);
  useEffect(() => {
    const t = setTimeout(() => makeImageFromView(ref).then(setShot, (e) => console.error(e)), 1000);
    return () => clearTimeout(t);
  }, []);
  return (
    <View style={{ width: SIZE, height: SIZE }}>
      <View ref={ref} collapsable={false} style={{ width: 170, height: 120, backgroundColor: '#5856D6', borderRadius: 16, padding: 12, gap: 8 }}>
        <RNText style={{ color: '#FFFFFF', fontSize: 20, fontWeight: '600' }}>Hello, Skia</RNText>
        <View style={{ flexDirection: 'row', gap: 8 }}>
          <View style={{ width: 40, height: 40, borderRadius: 20, backgroundColor: '#FF9500' }} />
          <Canvas style={{ width: 40, height: 40 }}><Circle cx={20} cy={20} r={18} color="#34C759" /></Canvas>
        </View>
      </View>
      <Canvas style={{ width: SIZE, height: 220, marginTop: 12 }}>
        <Fill color="#F2F2F7" />
        {shot && <Image image={shot} x={8} y={8} width={170} height={120} fit="fill" />}
        {shot && (
          <Group transform={[{ translate: [196, 20] }, { rotate: 0.2 }]}>
            <Image image={shot} x={0} y={0} width={136} height={96} fit="contain">
              <ColorMatrix matrix={GRAYSCALE} />
            </Image>
          </Group>
        )}
      </Canvas>
    </View>
  );
}

const BODIES = {
  Shapes, Paths, Paint, Text: Texts, Images, Gradients, Shaders, Filters, Effects, Paragraph: Paragraphs, SVG: Svgs, Snapshot,
  Timing, Clock, Gesture: Gestures, Textures, Atlas: Atlases, Vertices: Meshes, Skottie: Skotties, ViewShot: ViewShots,
};

export default function App() {
  const dark = useColorScheme() === 'dark';
  const [screen, setScreen] = useState('Shapes');
  const Body = BODIES[screen];
  return (
    <GestureHandlerRootView style={{ flex: 1 }}>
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
    </GestureHandlerRootView>
  );
}
