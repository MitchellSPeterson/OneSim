// react-native-svg in OneSim (issue #57). One screen per feature group; each is an iOS reference state
// (tests/fixtures/ios27/rn-svg-ios, `rr_states_svg` in scripts/compare-ios.sh).
import { StatusBar } from 'expo-status-bar';
import { Bell, Camera, Check, Heart, House, Mail, Search, Settings, Star, Trash2, User, X } from 'lucide-react-native';
import { useEffect, useRef, useState } from 'react';
import { Image, Linking, Pressable, Text as RNText, View, useColorScheme } from 'react-native';
import Svg, {
  Circle, ClipPath, Defs, Ellipse, FeBlend, FeColorMatrix, FeComposite, FeFlood, FeGaussianBlur, FeMerge, FeMergeNode,
  FeOffset, Filter, G, Image as SvgImage, Line, LinearGradient, Marker, Mask, Path, Pattern, Polygon,
  Polyline, RadialGradient, Rect, Stop, Symbol, SvgUri, SvgXml, Text, TextPath, TSpan, Use,
} from 'react-native-svg';
import { SvgCss } from 'react-native-svg/css';
import Logo from './assets/logo.svg';

const SCREENS = ['Shapes', 'Stroke', 'ViewBox', 'Transform', 'Gradient', 'Clip', 'Text', 'Defs', 'Filter', 'XML', 'Icons', 'Touch'];
const W = 354;
const H = 420;

function Shapes() {
  return (
    <Svg width={W} height={H}>
      <Rect x={10} y={10} width={100} height={70} fill="#FF3B30" />
      <Rect x={125} y={10} width={100} height={70} rx={16} ry={10} fill="#34C759" stroke="#1C1C1E" strokeWidth={2} />
      <Circle cx={290} cy={45} r={35} fill="#007AFF" />
      <Ellipse cx={60} cy={135} rx={50} ry={30} fill="#FF9500" opacity={0.8} />
      <Line x1={125} y1={110} x2={225} y2={160} stroke="#AF52DE" strokeWidth={6} />
      <Polyline points="245,160 265,110 285,150 305,105 325,155" fill="none" stroke="#5856D6" strokeWidth={4} />
      <Polygon points="60,180 110,270 10,270" fill="#FFCC00" stroke="#FF9500" strokeWidth={3} />
      <Path d="M140 200 C 140 175, 180 175, 180 200 S 220 225, 220 200 Q 260 165 300 205 T 340 205 L 340 280 H 140 Z" fill="#5AC8FA" />
      <Path d="M160 270 A 30 20 0 1 1 220 270" fill="none" stroke="#FF2D55" strokeWidth={4} />
      <Rect x="3%" y="72%" width="40%" height="12%" rx="4%" fill="#8E8E93" />
      <Circle cx="75%" cy="80%" r="10%" fill="#30B0C7" fillOpacity={0.6} stroke="#1C1C1E" strokeOpacity={0.4} strokeWidth={8} />
      <Path d="M20 380 l 30 -30 l 30 30 l 30 -30 l 30 30 v 30 h -120 z" fill="#FF6482" />
    </Svg>
  );
}

const STAR = 'M60 5 L75 45 L118 45 L83 70 L96 112 L60 86 L24 112 L37 70 L2 45 L45 45 Z';

function Stroke() {
  const zig = 'M10 30 L50 5 L90 30 L130 5 L170 30';
  return (
    <Svg width={W} height={H}>
      <Path d={zig} fill="none" stroke="#1C1C1E" strokeWidth={10} strokeLinejoin="miter" strokeLinecap="butt" />
      <Path d={zig} fill="none" stroke="#FF3B30" strokeWidth={10} strokeLinejoin="round" strokeLinecap="round" translateY={45} />
      <Path d={zig} fill="none" stroke="#007AFF" strokeWidth={10} strokeLinejoin="bevel" strokeLinecap="square" translateY={90} />
      <Path d="M190 30 L260 20 L330 30" fill="none" stroke="#34C759" strokeWidth={10} strokeMiterlimit={1} />
      <Path d="M190 70 L260 60 L330 70" fill="none" stroke="#34C759" strokeWidth={10} strokeMiterlimit={30} />
      <Line x1={190} y1={100} x2={340} y2={100} stroke="#5856D6" strokeWidth={6} strokeDasharray="16 8" />
      <Line x1={190} y1={120} x2={340} y2={120} stroke="#5856D6" strokeWidth={6} strokeDasharray={[4, 6, 12]} strokeDashoffset={5} strokeLinecap="round" />
      <Circle cx={60} cy={200} r={44} fill="none" stroke="#FF9500" strokeWidth={8} strokeDasharray="10, 6" strokeDashoffset={-3} />
      <G transform="translate(120 150)">
        <Path d={STAR} fill="#FFCC00" fillRule="evenodd" stroke="#1C1C1E" strokeWidth={2} />
      </G>
      <G transform="translate(240 150) scale(0.9)">
        <Path d={STAR} fill="#FFCC00" fillRule="nonzero" stroke="#1C1C1E" strokeWidth={2} strokeLinejoin="round" />
      </G>
      <Rect x={10} y={280} width={100} height={60} fill="#AF52DE" fillOpacity={0.35} stroke="#AF52DE" strokeOpacity={0.9} strokeWidth={6} />
      <G transform="translate(130 280) scale(3 1)">
        <Rect x={0} y={0} width={30} height={60} fill="none" stroke="#FF2D55" strokeWidth={2} vectorEffect="non-scaling-stroke" />
      </G>
      <G transform="translate(240 280) scale(3 1)">
        <Rect x={0} y={0} width={30} height={60} fill="none" stroke="#FF2D55" strokeWidth={2} />
      </G>
      <Path d="M10 370 h 330" stroke="#8E8E93" strokeWidth={14} strokeDasharray="0 20" strokeLinecap="round" />
      <Path d="M10 400 h 330" stroke="#30B0C7" strokeWidth={4} strokeDasharray="30 10 5 10" />
    </Svg>
  );
}

function Box({ children }) {
  return <View style={{ borderWidth: 1, borderColor: '#C7C7CC', margin: 3 }}>{children}</View>;
}

function Framed({ par, vb = '0 0 100 50' }) {
  return (
    <Box>
      <Svg width={108} height={80} viewBox={vb} preserveAspectRatio={par}>
        <Rect x={0} y={0} width={100} height={50} fill="#D1E9FF" />
        <Circle cx={25} cy={25} r={20} fill="#007AFF" />
        <Rect x={55} y={8} width={38} height={34} fill="#FF9500" />
      </Svg>
    </Box>
  );
}

function ViewBox() {
  const pars = ['none', 'xMinYMin meet', 'xMidYMid meet', 'xMaxYMax meet', 'xMinYMin slice', 'xMidYMid slice', 'xMaxYMax slice', 'xMidYMin meet', 'xMaxYMid slice'];
  return (
    <View style={{ width: W }}>
      <View style={{ flexDirection: 'row', flexWrap: 'wrap', justifyContent: 'center' }}>
        {pars.map((p) => <Framed key={p} par={p} />)}
      </View>
      <View style={{ flexDirection: 'row', justifyContent: 'center' }}>
        <Box>
          <Svg width={108} height={80} viewBox="-50 -25 100 50" color="#34C759">
            <Circle cx={0} cy={0} r={22} fill="currentColor" />
            <Rect x={-50} y={-25} width={100} height={50} fill="none" stroke="currentColor" strokeWidth={2} />
          </Svg>
        </Box>
        <Box>
          <Svg width={108} height={80} viewBox="0 0 40 40" color="#FF2D55">
            <Path d="M20 34 C 6 24 4 14 10 9 C 15 5 20 9 20 12 C 20 9 25 5 30 9 C 36 14 34 24 20 34 Z" fill="currentColor" stroke="#1C1C1E" strokeWidth={1} />
          </Svg>
        </Box>
        <Box>
          <Svg width="108" height="80" viewBox="0 0 200 100" preserveAspectRatio="xMidYMid meet">
            <Rect width="200" height="100" fill="#EDE7F6" />
            <Text x="100" y="62" fontSize="36" textAnchor="middle" fill="#5856D6">200×100</Text>
          </Svg>
        </Box>
      </View>
    </View>
  );
}

function Transform() {
  return (
    <Svg width={W} height={H}>
      <Rect x={20} y={20} width={60} height={60} fill="#C7C7CC" />
      <Rect x={20} y={20} width={60} height={60} fill="#FF3B30" opacity={0.8} transform="rotate(20 50 50)" />
      <Rect x={120} y={20} width={60} height={60} fill="#34C759" rotation={30} origin="150, 50" />
      <Rect x={220} y={20} width={60} height={60} fill="#007AFF" scale={0.6} origin={[250, 50]} />
      <Rect x={20} y={130} width={60} height={60} fill="#FF9500" transform="skewX(20)" />
      <Rect x={120} y={130} width={60} height={60} fill="#AF52DE" transform="skewY(15)" />
      <Rect x={0} y={0} width={60} height={60} fill="#5AC8FA" transform="matrix(0.866 0.5 -0.5 0.866 255 120)" />
      <Rect x={20} y={240} width={60} height={40} fill="#FFCC00" translate="10, 5" />
      <Rect x={120} y={240} width={60} height={40} fill="#FF2D55" transform={[{ translateX: 10 }, { rotate: '-15deg' }, { scaleY: 1.2 }]} />
      <G transform="translate(230 230) rotate(10)" opacity={0.5} fill="#1C1C1E">
        <Rect x={0} y={0} width={50} height={50} />
        <G transform="scale(0.5)" fill="#FF3B30">
          <Circle cx={150} cy={50} r={40} />
          <Circle cx={150} cy={150} r={40} fill="#34C759" />
        </G>
      </G>
      <G x={20} y={320} scaleX={1.5} skewX={-10}>
        <Polygon points="0,0 60,0 30,50" fill="#30B0C7" />
      </G>
      <G transform="translate(180 330)">
        {[0, 30, 60, 90, 120, 150].map((a) => (
          <Rect key={a} x={-40} y={-4} width={80} height={8} rx={4} fill="#5856D6" opacity={0.3 + a / 300} transform={`rotate(${a})`} />
        ))}
      </G>
    </Svg>
  );
}

function Gradient() {
  return (
    <Svg width={W} height={H}>
      <Defs>
        <LinearGradient id="lin" x1="0" y1="0" x2="1" y2="0">
          <Stop offset="0" stopColor="#FF3B30" />
          <Stop offset="0.5" stopColor="#FFCC00" stopOpacity={0.6} />
          <Stop offset="1" stopColor="#34C759" />
        </LinearGradient>
        <LinearGradient id="diag" x1="0%" y1="0%" x2="100%" y2="100%" gradientTransform="rotate(10)">
          <Stop offset="10%" stopColor="#5856D6" />
          <Stop offset="90%" stopColor="#5AC8FA" />
        </LinearGradient>
        <LinearGradient id="user" x1={20} y1={0} x2={120} y2={0} gradientUnits="userSpaceOnUse">
          <Stop offset={0} stopColor="#007AFF" />
          <Stop offset={1} stopColor="#FF2D55" />
        </LinearGradient>
        <RadialGradient id="rad" cx="50%" cy="50%" r="50%" fx="30%" fy="30%">
          <Stop offset="0" stopColor="#FFFFFF" />
          <Stop offset="1" stopColor="#007AFF" />
        </RadialGradient>
        <RadialGradient id="ring" cx={270} cy={190} r={60} gradientUnits="userSpaceOnUse">
          <Stop offset="0.6" stopColor="#FF9500" stopOpacity={0} />
          <Stop offset="0.8" stopColor="#FF9500" />
          <Stop offset="1" stopColor="#FF3B30" />
        </RadialGradient>
        <RadialGradient id="ell" cx="0.5" cy="0.5" rx="0.5" ry="0.25">
          <Stop offset="0" stopColor="#AF52DE" />
          <Stop offset="1" stopColor="#FFFFFF" />
        </RadialGradient>
      </Defs>
      <Rect x={10} y={10} width={334} height={50} rx={12} fill="url(#lin)" />
      <Rect x={10} y={70} width={160} height={80} fill="url(#diag)" />
      <Rect x={180} y={70} width={164} height={80} fill="none" stroke="url(#user)" strokeWidth={10} />
      <Circle cx={90} cy={220} r={60} fill="url(#rad)" />
      <Circle cx={270} cy={190} r={60} fill="url(#ring)" />
      <Ellipse cx={177} cy={320} rx={160} ry={40} fill="url(#ell)" />
      <Text x={177} y={405} fontSize={40} fontWeight="bold" textAnchor="middle" fill="url(#lin)" stroke="#1C1C1E" strokeWidth={0.5}>Gradient</Text>
    </Svg>
  );
}

function Clip() {
  return (
    <Svg width={W} height={H}>
      <Defs>
        <ClipPath id="circ">
          <Circle cx={80} cy={80} r={60} />
        </ClipPath>
        <ClipPath id="eo" clipRule="evenodd">
          <Path d="M200 20 h 140 v 120 h -140 z M240 50 h 60 v 60 h -60 z" clipRule="evenodd" />
        </ClipPath>
        <ClipPath id="word">
          <Text x={10} y={210} fontSize={56} fontWeight="900">CLIP</Text>
        </ClipPath>
        <LinearGradient id="fade" x1="0" y1="0" x2="1" y2="0">
          <Stop offset="0" stopColor="#FFFFFF" />
          <Stop offset="1" stopColor="#000000" />
        </LinearGradient>
        <Mask id="m" x={180} y={160} width={164} height={80} maskUnits="userSpaceOnUse">
          <Rect x={180} y={160} width={164} height={80} fill="url(#fade)" />
          <Circle cx={262} cy={200} r={20} fill="#000000" />
        </Mask>
        <Pattern id="dots" x={0} y={0} width={20} height={20} patternUnits="userSpaceOnUse">
          <Rect width={20} height={20} fill="#FFF4D6" />
          <Circle cx={10} cy={10} r={5} fill="#FF9500" />
        </Pattern>
        <Pattern id="stripes" width={0.25} height={0.25} patternContentUnits="objectBoundingBox" patternTransform="rotate(30)">
          <Rect width={0.125} height={0.25} fill="#5856D6" />
        </Pattern>
        <Pattern id="tiles" width={30} height={30} viewBox="0 0 10 10" patternUnits="userSpaceOnUse">
          <Path d="M0 0 L10 10 M10 0 L0 10" stroke="#34C759" strokeWidth={1.5} />
        </Pattern>
      </Defs>
      <G clipPath="url(#circ)">
        <Rect x={0} y={0} width={160} height={80} fill="#FF3B30" />
        <Rect x={0} y={80} width={160} height={80} fill="#007AFF" />
      </G>
      <Rect x={190} y={10} width={160} height={140} fill="#34C759" clipPath="url(#eo)" />
      <Rect x={0} y={150} width={180} height={80} fill="#FF2D55" clipPath="url(#word)" opacity={0.9} />
      <Rect x={180} y={160} width={164} height={80} fill="#007AFF" mask="url(#m)" />
      <Rect x={10} y={260} width={160} height={70} rx={10} fill="url(#dots)" stroke="#FF9500" />
      <Circle cx={262} cy={300} r={50} fill="url(#stripes)" stroke="#5856D6" strokeWidth={2} />
      <Rect x={10} y={340} width={334} height={70} fill="url(#tiles)" />
    </Svg>
  );
}

function Texts() {
  return (
    <Svg width={W} height={H}>
      <Defs>
        <Path id="curve" d="M20 330 Q 177 230 334 330" />
      </Defs>
      <Text x={10} y={34} fontSize={28} fontWeight="bold" fill="#1C1C1E">SVG text</Text>
      <Text x={10} y={62} fontSize={17} fill="#3A3A3C">The quick brown fox jumps</Text>
      <Text x={10} y={90} fontSize={20} fontWeight="300" fill="#007AFF">Light 20</Text>
      <Text x={130} y={90} fontSize={20} fontWeight="600" fill="#FF9500">Semibold</Text>
      <Text x={250} y={90} fontSize={20} fontStyle="italic" fill="#AF52DE">Italic</Text>
      <Text x={177} y={125} fontSize={16} textAnchor="middle" fill="#1C1C1E">middle anchor</Text>
      <Text x={344} y={150} fontSize={16} textAnchor="end" fill="#1C1C1E">end anchor</Text>
      <Text x={10} y={185} fontSize={18} fill="#1C1C1E">
        Plain <TSpan fill="#FF3B30" fontWeight="bold">bold red</TSpan>
        <TSpan dx={8} dy={-6} fontSize={12} fill="#34C759">raised</TSpan>
        <TSpan dy={6} dx={4}> back</TSpan>
      </Text>
      <Text x={10} y={220} fontSize={18} letterSpacing={6} fill="#5856D6">Spaced</Text>
      <Text x={180} y={220} fontSize={18} rotate={[0, 10, 20, 30, 40]} fill="#FF2D55">Rotate</Text>
      <Text x={10} y={262} fontSize={30} fontWeight="800" fill="none" stroke="#007AFF" strokeWidth={1.5}>Outline</Text>
      <Text x={180} y={262} fontSize={14} fill="#8E8E93">
        <TSpan x={180} dy={-10}>Line one</TSpan>
        <TSpan x={180} dy={18}>Line two</TSpan>
      </Text>
      <Path d="M20 330 Q 177 230 334 330" fill="none" stroke="#E5E5EA" />
      <Text fontSize={18} fill="#34C759">
        <TextPath href="#curve" startOffset="10%">Text along a quadratic curve</TextPath>
      </Text>
      <Text x={177} y={390} fontSize={24} fontWeight="bold" textAnchor="middle" fill="#FFCC00" stroke="#1C1C1E" strokeWidth={1} opacity={0.9}>
        Opacity & stroke
      </Text>
    </Svg>
  );
}

function Defs_() {
  return (
    <Svg width={W} height={H}>
      <Defs>
        <G id="pair">
          <Circle cx={20} cy={20} r={16} fill="#FF3B30" />
          <Rect x={30} y={8} width={24} height={24} fill="#007AFF" />
        </G>
        <Symbol id="heart" viewBox="0 0 40 40">
          <Path d="M20 34 C 6 24 4 14 10 9 C 15 5 20 9 20 12 C 20 9 25 5 30 9 C 36 14 34 24 20 34 Z" fill="#FF2D55" />
        </Symbol>
        <Marker id="arrow" viewBox="0 0 10 10" refX={5} refY={5} markerWidth={6} markerHeight={6} orient="auto">
          <Path d="M0 0 L10 5 L0 10 z" fill="#1C1C1E" />
        </Marker>
        <Marker id="dot" viewBox="0 0 10 10" refX={5} refY={5} markerWidth={5} markerHeight={5}>
          <Circle cx={5} cy={5} r={4} fill="#FF9500" />
        </Marker>
      </Defs>
      <Use href="#pair" x={10} y={10} />
      <Use href="#pair" x={80} y={10} opacity={0.5} />
      <Use href="#pair" x={150} y={10} transform="rotate(15 190 30)" />
      <Use href="#heart" x={230} y={0} width={40} height={40} />
      <Use href="#heart" x={270} y={0} width={70} height={70} />
      <Polyline points="20,140 80,90 140,140 200,90" fill="none" stroke="#1C1C1E" strokeWidth={2} markerStart="url(#dot)" markerMid="url(#dot)" markerEnd="url(#arrow)" />
      <Path d="M230 140 C 250 80, 320 80, 330 140" fill="none" stroke="#5856D6" strokeWidth={3} markerEnd="url(#arrow)" />
    </Svg>
  );
}

function Filters() {
  return (
    <Svg width={W} height={H}>
      <Defs>
        <Filter id="blur">
          <FeGaussianBlur stdDeviation={4} />
        </Filter>
        <Filter id="shadow" x="-20%" y="-20%" width="150%" height="150%">
          <FeOffset in="SourceAlpha" dx={6} dy={6} result="off" />
          <FeGaussianBlur in="off" stdDeviation={3} result="blur" />
          <FeFlood floodColor="#000000" floodOpacity={0.4} result="color" />
          <FeComposite in="color" in2="blur" operator="in" result="shadow" />
          <FeMerge>
            <FeMergeNode in="shadow" />
            <FeMergeNode in="SourceGraphic" />
          </FeMerge>
        </Filter>
        <Filter id="gray">
          <FeColorMatrix type="saturate" values={0} />
        </Filter>
        <Filter id="hue">
          <FeColorMatrix type="hueRotate" values={120} />
        </Filter>
        <Filter id="matrix">
          <FeColorMatrix type="matrix" values="0 0 1 0 0  0 1 0 0 0  1 0 0 0 0  0 0 0 1 0" />
        </Filter>
        <Filter id="multiply" x="0" y="0" width="100%" height="100%">
          <FeFlood floodColor="#5AC8FA" result="flood" />
          <FeBlend in="SourceGraphic" in2="flood" mode="multiply" />
        </Filter>
      </Defs>
      <Circle cx={60} cy={60} r={40} fill="#FF3B30" filter="url(#blur)" />
      <Rect x={130} y={20} width={90} height={80} rx={12} fill="#34C759" filter="url(#shadow)" />
      <Rect x={250} y={20} width={90} height={80} fill="#FF9500" filter="url(#gray)" />
      <Rect x={10} y={140} width={100} height={80} fill="#FF3B30" filter="url(#hue)" />
      <Rect x={130} y={140} width={100} height={80} fill="#FF3B30" filter="url(#matrix)" />
      <Rect x={250} y={140} width={94} height={80} fill="#FFCC00" filter="url(#multiply)" />
      <G filter="url(#shadow)">
        <Text x={20} y={300} fontSize={40} fontWeight="bold" fill="#5856D6">Filters</Text>
      </G>
      <Path d="M200 260 l 40 80 l 40 -80 l 40 80" fill="none" stroke="#007AFF" strokeWidth={8} filter="url(#blur)" />
    </Svg>
  );
}

const XML = `<svg width="160" height="120" viewBox="0 0 160 120">
  <defs><linearGradient id="g" x1="0" x2="0" y1="0" y2="1"><stop offset="0" stop-color="#FFCC00"/><stop offset="1" stop-color="#FF9500"/></linearGradient></defs>
  <rect x="4" y="4" width="152" height="112" rx="18" fill="url(#g)"/>
  <circle cx="56" cy="56" r="22" fill="#FFFFFF"/>
  <path d="M100 86 l20 -36 l20 36 z" fill="currentColor" stroke="#1C1C1E" stroke-width="2"/>
  <text x="80" y="108" font-size="14" text-anchor="middle" fill="#1C1C1E">SvgXml</text>
</svg>`;

const CSS = `<svg width="160" height="120" viewBox="0 0 160 120">
  <style>
    .card { fill: #E5F1FF; stroke: #007AFF; stroke-width: 3; }
    #mark { fill: #FF2D55; }
    circle.small { fill: #34C759; opacity: 0.8; }
    text { font-size: 14px; fill: #1C1C1E; }
  </style>
  <rect class="card" x="4" y="4" width="152" height="112" rx="14"/>
  <circle id="mark" cx="50" cy="52" r="24"/>
  <circle class="small" cx="110" cy="52" r="16"/>
  <text x="80" y="104" text-anchor="middle">SvgCss</text>
</svg>`;

function Xml() {
  const uri = Image.resolveAssetSource(require('./assets/badge.xml')).uri;
  return (
    <View style={{ width: W, flexDirection: 'row', flexWrap: 'wrap', justifyContent: 'space-between', rowGap: 16 }}>
      <SvgXml xml={XML} color="#5856D6" />
      <SvgCss xml={CSS} />
      <SvgUri uri={uri} width={120} height={120} />
      <SvgXml xml={XML} width={160} height={80} color="#34C759" />
      <SvgXml xml={'<svg viewBox="0 0 10 10"><circle cx="5" cy="5" r="4" fill="#FF3B30"/></svg>'} width={60} height={60} />
      <Logo width={120} height={60} />
      <Logo width={240} height={120} />
    </View>
  );
}

const ICONS = [Heart, Star, Camera, Bell, Settings, Search, House, User, Mail, Trash2, Check, X];

function Icons({ dark }) {
  const fg = dark ? '#FFFFFF' : '#1C1C1E';
  return (
    <View style={{ width: W }}>
      <View style={{ flexDirection: 'row', flexWrap: 'wrap', gap: 12 }}>
        {ICONS.map((Icon, i) => <Icon key={i} color={fg} size={48} />)}
      </View>
      <View style={{ flexDirection: 'row', alignItems: 'center', gap: 12, marginTop: 20 }}>
        <Heart color="#FF2D55" fill="#FF2D55" size={56} />
        <Star color="#FFCC00" fill="#FFCC00" size={40} strokeWidth={1} />
        <Bell color="#007AFF" size={64} strokeWidth={1.25} />
        <Camera color="#34C759" size={32} strokeWidth={3} />
        <Settings color="#AF52DE" size={72} absoluteStrokeWidth />
      </View>
      <View style={{ flexDirection: 'row', alignItems: 'center', gap: 12, marginTop: 20 }}>
        <Logo width={120} height={60} />
        <Logo width={180} height={90} opacity={0.6} />
      </View>
    </View>
  );
}

function Touch() {
  const [count, setCount] = useState({ circle: 0, square: 0, group: 0 });
  const tap = (k) => () => setCount((c) => ({ ...c, [k]: c[k] + 1 }));
  return (
    <View style={{ width: W, alignItems: 'center' }}>
      <Svg width={W} height={300}>
        <Rect x={0} y={0} width={W} height={300} fill="#F2F2F7" />
        <Circle cx={90} cy={90} r={60} fill={count.circle % 2 ? '#34C759' : '#007AFF'} onPress={tap('circle')} />
        <Rect x={190} y={30} width={120} height={120} fill={count.square % 2 ? '#FF9500' : '#FF3B30'} onPress={tap('square')} />
        <G onPress={tap('group')}>
          <Circle cx={90} cy={230} r={40} fill="#AF52DE" />
          <Circle cx={170} cy={230} r={40} fill="#AF52DE" />
        </G>
        <Rect x={230} y={190} width={100} height={80} fill="#1C1C1E" opacity={0.15} pointerEvents="none" />
        <Circle cx={280} cy={230} r={30} fill="none" stroke="#5856D6" strokeWidth={12} onPress={tap('circle')} />
      </Svg>
      <RNText style={{ fontSize: 17, marginTop: 16, color: '#1C1C1E' }}>
        {`circle ${count.circle} · square ${count.square} · group ${count.group}`}
      </RNText>
    </View>
  );
}

// Not an iOS reference state: the wire test (frameworks/react-native/guest/run-svg.mjs) opens it with a launch URL
// containing "probe" and reads the answers of the element methods and events from the text below.
function Probe() {
  const [out, setOut] = useState({});
  const put = (k, v) => setOut((o) => ({ ...o, [k]: v }));
  const svg = useRef(null), rect = useRef(null), ring = useRef(null), path = useRef(null), moved = useRef(null);
  const run = () => {
    put('bbox', rect.current.getBBox());
    put('ringFill', ring.current.getBBox({ fill: true, stroke: false, markers: false, clipped: false }));
    put('ringAll', ring.current.getBBox());
    put('inFill', [rect.current.isPointInFill({ x: 30, y: 30 }), rect.current.isPointInFill({ x: 5, y: 5 }), moved.current.isPointInFill({ x: 5, y: 5 })]);
    put('inStroke', [ring.current.isPointInStroke({ x: 170, y: 40 }), ring.current.isPointInStroke({ x: 150, y: 40 })]);
    put('length', path.current.getTotalLength());
    put('points', [path.current.getPointAtLength(50), path.current.getPointAtLength(125)]);
    put('ctm', moved.current.getCTM());
    svg.current.toDataURL((b64) => put('png', b64), { width: 100, height: 50 });
  };
  return (
    <View style={{ width: W }}>
      <Svg ref={svg} width={360} height={240} viewBox="0 0 240 160">
        <Rect ref={rect} x={20} y={20} width={60} height={40} fill="#FF3B30" onLayout={(e) => put('layout', e.nativeEvent.layout)} />
        <Circle ref={ring} cx={150} cy={40} r={20} fill="none" stroke="#007AFF" strokeWidth={10} />
        <Path ref={path} d="M10 100 h100 v50" fill="none" stroke="#34C759" strokeWidth={2} />
        <G transform="translate(200 100) scale(2)">
          <Rect ref={moved} x={0} y={0} width={10} height={10} fill="#AF52DE" />
        </G>
        <SvgImage href={require('./assets/dot.png')} x={120} y={120} onLoad={(e) => put('load', e.nativeEvent.source)} />
      </Svg>
      <Pressable onPress={run} style={{ padding: 8 }}><RNText>Run probe</RNText></Pressable>
      <RNText>{`probe:${JSON.stringify(out)}`}</RNText>
    </View>
  );
}

const BODIES = { Shapes, Stroke, ViewBox, Transform, Gradient, Clip, Text: Texts, Defs: Defs_, Filter: Filters, XML: Xml, Icons, Touch, Probe };

export default function App() {
  const dark = useColorScheme() === 'dark';
  const [screen, setScreen] = useState('Shapes');
  useEffect(() => { Linking.getInitialURL().then((u) => u && u.includes('probe') && setScreen('Probe'), () => {}); }, []);
  const Body = BODIES[screen];
  return (
    <View style={{ flex: 1, backgroundColor: dark ? '#000000' : '#FFFFFF', paddingTop: 64, alignItems: 'center' }}>
      <StatusBar style={dark ? 'light' : 'dark'} />
      <View style={{ flexDirection: 'row', flexWrap: 'wrap', justifyContent: 'center', gap: 6, marginBottom: 14, width: 380 }}>
        {SCREENS.map((s) => (
          <Pressable key={s} onPress={() => setScreen(s)}
            style={{ paddingHorizontal: 10, paddingVertical: 6, borderRadius: 14, backgroundColor: s === screen ? '#007AFF' : dark ? '#2C2C2E' : '#E5E5EA' }}>
            <RNText style={{ fontSize: 14, color: s === screen ? '#FFFFFF' : dark ? '#FFFFFF' : '#1C1C1E' }}>{s}</RNText>
          </Pressable>
        ))}
      </View>
      <Body dark={dark} />
    </View>
  );
}
