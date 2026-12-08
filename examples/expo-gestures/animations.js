// React Native animations on the session clock (issue #201): a second entry of this app (`/animations.bundle`), driven
// by frameworks/react-native/guest/run-animations.mjs. "Start" starts every kind of animation at once; the test reads
// their values from the tree at given session times. Linear curves, so the expected values are easy to compute.
import { useEffect, useRef, useState } from 'react';
import { registerRootComponent } from 'expo';
import { Animated as RNAnimated, Easing as RNEasing, Pressable, Text, View } from 'react-native';
import Animated, {
  Easing, runOnJS, useAnimatedStyle, useFrameCallback, useSharedValue, withDecay, withDelay, withRepeat, withSequence, withSpring, withTiming,
} from 'react-native-reanimated';

const linear = { duration: 600, easing: Easing.linear };
const box = { width: 40, height: 20, backgroundColor: 'teal', margin: 2 };

function App() {
  const [go, setGo] = useState(false);
  const [phase, setPhase] = useState('idle'); // the second leg, started from JS when the first ends (runOnJS -> effect)
  const timing = useSharedValue(0), spring = useSharedValue(0), decay = useSharedValue(0), repeat = useSharedValue(0);
  const sequence = useSharedValue(0), delay = useSharedValue(0), chained = useSharedValue(0);
  const frame = useSharedValue(0), since = useSharedValue(0), rafFirst = useSharedValue(-1), rafLast = useSharedValue(-1);
  const rn = useRef(new RNAnimated.Value(0)).current;
  const frames = useFrameCallback((info) => { frame.value = info.timestamp; since.value = info.timeSinceFirstFrame; }, false);

  useEffect(() => {
    if (!go) return;
    timing.value = withTiming(300, linear, (done) => done && runOnJS(setPhase)('second'));
    spring.value = withSpring(100, { mass: 1, stiffness: 100, damping: 10 });
    decay.value = withDecay({ velocity: 500, deceleration: 0.998 });
    repeat.value = withRepeat(withTiming(360, { duration: 1000, easing: Easing.linear }), -1);
    sequence.value = withSequence(withTiming(100, { duration: 200, easing: Easing.linear }), withTiming(0, { duration: 200, easing: Easing.linear }));
    delay.value = withDelay(200, withTiming(100, { duration: 200, easing: Easing.linear }));
    frames.setActive(true);
    RNAnimated.timing(rn, { toValue: 300, duration: 600, easing: RNEasing.linear, useNativeDriver: false }).start();
    let id, first;
    const loop = (ts) => { first ??= ts; rafFirst.value = first; rafLast.value = ts; id = requestAnimationFrame(loop); };
    id = requestAnimationFrame(loop);
    return () => cancelAnimationFrame(id);
  }, [go]);
  useEffect(() => {
    if (phase === 'second') chained.value = withTiming(100, { duration: 200, easing: Easing.linear });
  }, [phase]);

  const style = (sv, key) => useAnimatedStyle(() => ({ transform: [{ [key]: sv.value }] }));
  const t = style(timing, 'translateX'), sp = style(spring, 'translateX'), dc = style(decay, 'translateX');
  const rp = useAnimatedStyle(() => ({ transform: [{ rotate: `${repeat.value}deg` }] }));
  const sq = style(sequence, 'translateX'), dl = style(delay, 'translateX'), ch = style(chained, 'translateX');
  const fc = useAnimatedStyle(() => ({ transform: [{ translateX: frame.value }, { translateY: since.value }] }));
  const rf = useAnimatedStyle(() => ({ transform: [{ translateX: rafLast.value }, { translateY: rafFirst.value }] }));
  return (
    <View style={{ flex: 1, paddingTop: 60 }}>
      <Pressable testID="start" onPress={() => setGo(true)}><Text>Start</Text></Pressable>
      <Text testID="phase">Phase: {phase}</Text>
      <Animated.View testID="timing" style={[box, t]} />
      <Animated.View testID="spring" style={[box, sp]} />
      <Animated.View testID="decay" style={[box, dc]} />
      <Animated.View testID="repeat" style={[box, rp]} />
      <Animated.View testID="sequence" style={[box, sq]} />
      <Animated.View testID="delay" style={[box, dl]} />
      <Animated.View testID="chained" style={[box, ch]} />
      <Animated.View testID="frame" style={[box, fc]} />
      <Animated.View testID="raf" style={[box, rf]} />
      <RNAnimated.View testID="rn" style={[box, { transform: [{ translateX: rn }] }]} />
      {go && <Animated.View testID="css" style={[box, { animationName: { from: { opacity: 0 }, to: { opacity: 1 } }, animationDuration: '600ms', animationTimingFunction: 'linear' }]} />}
      <Animated.View testID="transition" style={[box, { width: go ? 340 : 40, transitionProperty: 'width', transitionDuration: '600ms', transitionTimingFunction: 'linear' }]} />
    </View>
  );
}

registerRootComponent(App);
