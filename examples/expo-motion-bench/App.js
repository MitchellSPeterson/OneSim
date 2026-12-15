import { useRef, useState } from 'react';
import {
  Animated as RNAnimated,
  Easing as RNEasing,
  KeyboardAvoidingView,
  Modal,
  Platform,
  Pressable,
  RefreshControl,
  ScrollView,
  StyleSheet,
  Switch,
  Text,
  TextInput,
  View,
} from 'react-native';
import { Gesture, GestureDetector, GestureHandlerRootView } from 'react-native-gesture-handler';
import Animated, {
  FadeIn,
  FadeOut,
  LinearTransition,
  useAnimatedStyle,
  useSharedValue,
  withDecay,
  withSpring,
  withTiming,
} from 'react-native-reanimated';
import { Screen, ScreenStack } from 'react-native-screens';

export default function App() {
  const [tab, setTab] = useState('scroll');

  return (
    <GestureHandlerRootView style={styles.root}>
      <View style={styles.header}>
        <Text style={styles.title}>Expo Motion Bench</Text>
      </View>

      <View style={styles.tabBar}>
        {[
          ['scroll', 'Scroll'],
          ['modals', 'Modals'],
          ['transforms', 'Transforms'],
          ['gestures', 'Gestures'],
        ].map(([id, label]) => (
          <Pressable
            key={id}
            onPress={() => setTab(id)}
            style={[styles.tabPill, tab === id && styles.tabPillActive]}
          >
            <Text style={[styles.tabText, tab === id && styles.tabTextActive]}>{label}</Text>
          </Pressable>
        ))}
      </View>

      <View style={styles.content}>
        {tab === 'scroll' && <ScrollTab />}
        {tab === 'modals' && <ModalsAndStackTab />}
        {tab === 'transforms' && <TransformsAndKeyboardTab />}
        {tab === 'gestures' && <GesturesAndLayoutTab />}
      </View>
    </GestureHandlerRootView>
  );
}

function ScrollTab() {
  const [mode, setMode] = useState('normal'); // normal | fast | nobounce | paging
  const [refreshing, setRefreshing] = useState(false);
  const scrollRef = useRef(null);

  const onRefresh = () => {
    setRefreshing(true);
    setTimeout(() => setRefreshing(false), 700);
  };

  return (
    <View style={styles.flex1}>
      <View style={styles.rowGap}>
        {[
          ['normal', 'Normal'],
          ['fast', 'Fast'],
          ['nobounce', 'NoBounce'],
          ['paging', 'Paging'],
        ].map(([id, label]) => (
          <Pressable key={id} onPress={() => setMode(id)} style={[styles.chip, mode === id && styles.chipActive]}>
            <Text style={[styles.chipText, mode === id && styles.chipTextActive]}>{label}</Text>
          </Pressable>
        ))}
      </View>

      {mode === 'paging' ? (
        <ScrollView horizontal pagingEnabled style={styles.pager} showsHorizontalScrollIndicator={false}>
          {['#2563EB', '#7C3AED', '#EA580C', '#059669'].map((bg, i) => (
            <View key={i} style={[styles.pageCard, { backgroundColor: bg }]}>
              <Text style={styles.pageText}>RN Page {i}</Text>
            </View>
          ))}
        </ScrollView>
      ) : (
        <ScrollView
          ref={scrollRef}
          style={styles.flex1}
          contentContainerStyle={styles.scrollPad}
          bounces={mode !== 'nobounce'}
          decelerationRate={mode === 'fast' ? 'fast' : 'normal'}
          refreshControl={<RefreshControl refreshing={refreshing} onRefresh={onRefresh} tintColor="#2563EB" />}
        >
          <View style={styles.rowGap}>
            <Pressable
              onPress={() => scrollRef.current?.scrollTo({ y: 900, animated: true })}
              style={styles.actionBtn}
            >
              <Text style={styles.actionBtnText}>Animated ScrollTo 900</Text>
            </Pressable>
            <Pressable
              onPress={() => scrollRef.current?.scrollTo({ y: 0, animated: true })}
              style={styles.secondaryBtn}
            >
              <Text style={styles.secondaryBtnText}>Top</Text>
            </Pressable>
          </View>
          {Array.from({ length: 28 }, (_, i) => (
            <View key={i} style={styles.scrollRow}>
              <Text style={styles.rowTitle}>RN Scroll Row {i}</Text>
              <Text style={styles.rowSub}>deceleration={mode}</Text>
            </View>
          ))}
        </ScrollView>
      )}
    </View>
  );
}

function ModalsAndStackTab() {
  const [slideModal, setSlideModal] = useState(false);
  const [fadeModal, setFadeModal] = useState(false);
  const [sheetModal, setSheetModal] = useState(false);
  const [modalEvents, setModalEvents] = useState('none');
  const [switchVal, setSwitchVal] = useState(false);
  const [pressedState, setPressedState] = useState(false);
  const [pushed, setPushed] = useState(false);

  return (
    <ScrollView contentContainerStyle={styles.scrollPad}>
      <Text style={styles.sectionTitle}>Modals (event: {modalEvents})</Text>
      <View style={styles.rowGap}>
        <Pressable onPress={() => setSlideModal(true)} style={styles.actionBtn}>
          <Text style={styles.actionBtnText}>Slide Modal</Text>
        </Pressable>
        <Pressable onPress={() => setFadeModal(true)} style={styles.actionBtn}>
          <Text style={styles.actionBtnText}>Fade Modal</Text>
        </Pressable>
        <Pressable onPress={() => setSheetModal(true)} style={styles.actionBtn}>
          <Text style={styles.actionBtnText}>PageSheet</Text>
        </Pressable>
      </View>

      <Text style={styles.sectionTitle}>Switch & Pressable</Text>
      <View style={styles.cardRow}>
        <Text style={styles.rowTitle}>iOS Switch ({switchVal ? 'ON' : 'OFF'})</Text>
        <Switch value={switchVal} onValueChange={setSwitchVal} />
      </View>

      <Pressable
        onPressIn={() => setPressedState(true)}
        onPressOut={() => setPressedState(false)}
        style={({ pressed }) => [styles.pressBox, (pressed || pressedState) && styles.pressBoxActive]}
      >
        <Text style={styles.rowTitle}>{pressedState ? 'Pressed!' : 'Hold to Test Pressable'}</Text>
      </Pressable>

      <Text style={styles.sectionTitle}>RNSScreenStack Push / Pop</Text>
      <View style={styles.stackPreview}>
        <ScreenStack style={styles.flex1}>
          <Screen key="root" activityState={2} style={StyleSheet.absoluteFill}>
            <View style={styles.stackScreen}>
              <Text style={styles.rowTitle}>Root Screen</Text>
              <Pressable onPress={() => setPushed(true)} style={styles.actionBtn}>
                <Text style={styles.actionBtnText}>Push Detail</Text>
              </Pressable>
            </View>
          </Screen>
          {pushed && (
            <Screen
              key="detail"
              activityState={2}
              stackAnimation="default"
              gestureEnabled
              onDismissed={() => setPushed(false)}
              style={StyleSheet.absoluteFill}
            >
              <View style={[styles.stackScreen, { backgroundColor: '#EEF2FF' }]}>
                <Text style={styles.rowTitle}>Detail Screen</Text>
                <Pressable onPress={() => setPushed(false)} style={styles.actionBtn}>
                  <Text style={styles.actionBtnText}>Pop Screen</Text>
                </Pressable>
              </View>
            </Screen>
          )}
        </ScreenStack>
      </View>

      <Modal visible={slideModal} transparent animationType="slide" onDismiss={() => setModalEvents('slide dismissed')}>
        <View style={styles.modalBackdrop}>
          <View style={styles.modalCard}>
            <Text style={styles.rowTitle}>Slide Modal</Text>
            <Pressable onPress={() => setSlideModal(false)} style={styles.actionBtn}>
              <Text style={styles.actionBtnText}>Close Slide</Text>
            </Pressable>
          </View>
        </View>
      </Modal>

      <Modal visible={fadeModal} transparent animationType="fade" onDismiss={() => setModalEvents('fade dismissed')}>
        <View style={styles.modalBackdrop}>
          <View style={styles.modalCard}>
            <Text style={styles.rowTitle}>Fade Modal</Text>
            <Pressable onPress={() => setFadeModal(false)} style={styles.actionBtn}>
              <Text style={styles.actionBtnText}>Close Fade</Text>
            </Pressable>
          </View>
        </View>
      </Modal>

      <Modal
        visible={sheetModal}
        presentationStyle="pageSheet"
        animationType="slide"
        onRequestClose={() => setSheetModal(false)}
        onDismiss={() => setModalEvents('sheet dismissed')}
      >
        <View style={styles.sheetContainer}>
          <Text style={styles.title}>PageSheet Modal</Text>
          <Pressable onPress={() => setSheetModal(false)} style={styles.actionBtn}>
            <Text style={styles.actionBtnText}>Dismiss Sheet</Text>
          </Pressable>
        </View>
      </Modal>
    </ScrollView>
  );
}

function TransformsAndKeyboardTab() {
  const [active, setActive] = useState(false);
  const [text, setText] = useState('');
  const scaleAnim = useRef(new RNAnimated.Value(1)).current;
  const rotAnim = useRef(new RNAnimated.Value(0)).current;

  const toggleTransform = () => {
    const next = !active;
    setActive(next);
    RNAnimated.parallel([
      RNAnimated.timing(scaleAnim, { toValue: next ? 1.45 : 1, duration: 350, easing: RNEasing.out(RNEasing.cubic), useNativeDriver: true }),
      RNAnimated.timing(rotAnim, { toValue: next ? 1 : 0, duration: 350, easing: RNEasing.out(RNEasing.cubic), useNativeDriver: true }),
    ]).start();
  };

  const rotate = rotAnim.interpolate({ inputRange: [0, 1], outputRange: ['0deg', '45deg'] });

  return (
    <KeyboardAvoidingView style={styles.flex1} behavior={Platform.OS === 'ios' ? 'padding' : 'height'}>
      <View style={styles.kbWrap}>
        <Pressable onPress={toggleTransform} style={styles.actionBtn}>
          <Text style={styles.actionBtnText}>Animate Transform</Text>
        </Pressable>

        <View style={styles.stage}>
          <RNAnimated.View style={[styles.txBox, { transform: [{ scale: scaleAnim }, { rotate }] }]}>
            <Text style={styles.txLabel}>Scale+Rot</Text>
          </RNAnimated.View>
          <View style={[styles.txBox, { backgroundColor: '#9333EA', transform: [{ skewX: '18deg' }, { scaleY: 0.8 }] }]}>
            <Text style={styles.txLabel}>Skew</Text>
          </View>
        </View>

        <TextInput
          value={text}
          onChangeText={setText}
          placeholder="Tap to test KeyboardAvoidingView"
          style={styles.input}
        />
      </View>
    </KeyboardAvoidingView>
  );
}

function GesturesAndLayoutTab() {
  const [log, setLog] = useState('Idle');
  const [items, setItems] = useState([1, 2, 3]);
  const tx = useSharedValue(0);

  const pan = Gesture.Pan()
    .onUpdate((e) => {
      tx.value = e.translationX;
    })
    .onEnd((e) => {
      tx.value = withDecay({ velocity: e.velocityX, deceleration: 0.998, clamp: [-120, 120] });
    });

  const doubleTap = Gesture.Tap()
    .numberOfTaps(2)
    .runOnJS(true)
    .onEnd(() => setLog('Double Tap'));
  const singleTap = Gesture.Tap()
    .runOnJS(true)
    .onEnd(() => setLog('Single Tap'));
  const exclusiveTap = Gesture.Exclusive(doubleTap, singleTap);

  const puckStyle = useAnimatedStyle(() => ({
    transform: [{ translateX: tx.value }],
  }));

  return (
    <ScrollView contentContainerStyle={styles.scrollPad}>
      <Text style={styles.sectionTitle}>Pan + Velocity Decay</Text>
      <View style={styles.track}>
        <GestureDetector gesture={pan}>
          <Animated.View style={[styles.puck, puckStyle]}>
            <Text style={styles.txLabel}>Fling</Text>
          </Animated.View>
        </GestureDetector>
      </View>
      <Pressable onPress={() => { tx.value = withSpring(0); }} style={styles.secondaryBtn}>
        <Text style={styles.secondaryBtnText}>Reset Puck</Text>
      </Pressable>

      <Text style={styles.sectionTitle}>Exclusive Tap: {log}</Text>
      <GestureDetector gesture={exclusiveTap}>
        <View style={styles.pressBox}>
          <Text style={styles.rowTitle}>Tap Once or Twice</Text>
        </View>
      </GestureDetector>

      <Text style={styles.sectionTitle}>Reanimated Entering / Exiting / Layout</Text>
      <View style={styles.rowGap}>
        <Pressable onPress={() => setItems((xs) => [Date.now() % 1000, ...xs])} style={styles.actionBtn}>
          <Text style={styles.actionBtnText}>Prepend Item</Text>
        </Pressable>
        <Pressable onPress={() => setItems((xs) => xs.slice(1))} style={styles.secondaryBtn}>
          <Text style={styles.secondaryBtnText}>Remove First</Text>
        </Pressable>
      </View>
      {items.map((id) => (
        <Animated.View
          key={id}
          entering={FadeIn.duration(220)}
          exiting={FadeOut.duration(220)}
          layout={LinearTransition.springify()}
          style={styles.scrollRow}
        >
          <Text style={styles.rowTitle}>Animated Item #{id}</Text>
        </Animated.View>
      ))}
    </ScrollView>
  );
}

const styles = StyleSheet.create({
  root: { flex: 1, backgroundColor: '#F8FAFC', paddingTop: 58 },
  flex1: { flex: 1 },
  header: { paddingHorizontal: 16, paddingBottom: 10 },
  title: { fontSize: 28, fontWeight: '700', color: '#0F172A' },
  tabBar: { flexDirection: 'row', gap: 6, paddingHorizontal: 16, paddingBottom: 10 },
  tabPill: { paddingHorizontal: 12, paddingVertical: 8, borderRadius: 999, backgroundColor: '#E2E8F0' },
  tabPillActive: { backgroundColor: '#2563EB' },
  tabText: { fontSize: 13, fontWeight: '600', color: '#334155' },
  tabTextActive: { color: '#FFFFFF' },
  content: { flex: 1 },
  scrollPad: { padding: 16, gap: 12 },
  rowGap: { flexDirection: 'row', flexWrap: 'wrap', gap: 8, paddingHorizontal: 16, paddingVertical: 8 },
  chip: { paddingHorizontal: 12, paddingVertical: 6, borderRadius: 16, backgroundColor: '#E2E8F0' },
  chipActive: { backgroundColor: '#0F172A' },
  chipText: { fontSize: 13, fontWeight: '600', color: '#334155' },
  chipTextActive: { color: '#FFFFFF' },
  pager: { height: 260, marginTop: 24 },
  pageCard: { width: 370, height: 240, marginHorizontal: 16, borderRadius: 20, justifyContent: 'center', alignItems: 'center' },
  pageText: { fontSize: 26, fontWeight: '700', color: '#FFFFFF' },
  actionBtn: { backgroundColor: '#2563EB', paddingHorizontal: 14, paddingVertical: 10, borderRadius: 10, alignSelf: 'flex-start' },
  actionBtnText: { color: '#FFFFFF', fontWeight: '600', fontSize: 14 },
  secondaryBtn: { backgroundColor: '#E2E8F0', paddingHorizontal: 14, paddingVertical: 10, borderRadius: 10, alignSelf: 'flex-start' },
  secondaryBtnText: { color: '#0F172A', fontWeight: '600', fontSize: 14 },
  scrollRow: { padding: 16, borderRadius: 12, backgroundColor: '#FFFFFF', flexDirection: 'row', justifyContent: 'space-between' },
  rowTitle: { fontSize: 16, fontWeight: '600', color: '#0F172A' },
  rowSub: { fontSize: 13, color: '#64748B' },
  sectionTitle: { fontSize: 14, fontWeight: '700', color: '#475569', marginTop: 6 },
  cardRow: { padding: 14, borderRadius: 12, backgroundColor: '#FFFFFF', flexDirection: 'row', justifyContent: 'space-between', alignItems: 'center' },
  pressBox: { padding: 18, borderRadius: 12, backgroundColor: '#E2E8F0', alignItems: 'center' },
  pressBoxActive: { backgroundColor: '#93C5FD', transform: [{ scale: 0.97 }] },
  stackPreview: { height: 200, borderRadius: 14, overflow: 'hidden', backgroundColor: '#FFFFFF' },
  stackScreen: { flex: 1, padding: 16, justifyContent: 'center', alignItems: 'center', gap: 12, backgroundColor: '#FFFFFF' },
  modalBackdrop: { flex: 1, backgroundColor: 'rgba(0,0,0,0.35)', justifyContent: 'center', alignItems: 'center', padding: 24 },
  modalCard: { width: '100%', padding: 24, borderRadius: 20, backgroundColor: '#FFFFFF', gap: 16, alignItems: 'center' },
  sheetContainer: { flex: 1, padding: 24, justifyContent: 'center', alignItems: 'center', gap: 16, backgroundColor: '#FFFFFF' },
  kbWrap: { flex: 1, padding: 16, justifyContent: 'space-between' },
  stage: { height: 220, flexDirection: 'row', justifyContent: 'space-around', alignItems: 'center' },
  txBox: { width: 92, height: 92, borderRadius: 18, backgroundColor: '#2563EB', justifyContent: 'center', alignItems: 'center' },
  txLabel: { color: '#FFFFFF', fontWeight: '700', fontSize: 13 },
  input: { height: 48, borderRadius: 12, borderWidth: 1, borderColor: '#CBD5E1', paddingHorizontal: 14, backgroundColor: '#FFFFFF' },
  track: { height: 64, borderRadius: 32, backgroundColor: '#E2E8F0', justifyContent: 'center', alignItems: 'center' },
  puck: { width: 72, height: 48, borderRadius: 24, backgroundColor: '#EA580C', justifyContent: 'center', alignItems: 'center' },
});
