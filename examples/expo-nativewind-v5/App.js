// NativeWind v5 (react-native-css, Tailwind 4) in the OneSim guest (issue #193). Same screen as examples/expo-nativewind-v4.
// Screenshots: tests/fixtures/ios27/rn-nativewind-ios (v5-*). Guest check: frameworks/react-native/guest/run-nativewind.mjs.
import './global.css';
import { useState } from 'react';
import { Appearance, Pressable, ScrollView, Text, TextInput, useColorScheme, View } from 'react-native';
import { SafeAreaProvider, SafeAreaView } from 'react-native-safe-area-context';
import { styled, vars } from 'nativewind';

// styled + nativeStyleMapping: the className's text color becomes the `tint` prop.
function RawDot({ tint, style, testID }) {
  return <View testID={testID} style={[{ backgroundColor: tint }, style]} />;
}
const Dot = styled(RawDot, { className: { target: 'style', nativeStyleMapping: { color: 'tint' } } });

// styled: two class name props, each to its own style prop.
function RawMeter({ trackStyle, fillStyle, value, testID }) {
  return (
    <View testID={testID} style={trackStyle}>
      <View testID={`${testID}-fill`} style={[fillStyle, { width: `${value}%` }]} />
    </View>
  );
}
const Meter = styled(RawMeter, { trackClassName: 'trackStyle', fillClassName: 'fillStyle' });

const accent = vars({ '--brand': 'rgb(225 29 72)' });

export default function App() {
  const colorScheme = useColorScheme();
  const toggleColorScheme = () => Appearance.setColorScheme(colorScheme === 'dark' ? 'light' : 'dark');
  const [on, setOn] = useState(false);
  const [spin, setSpin] = useState(false);
  return (
    <SafeAreaProvider>
      <SafeAreaView testID="screen" className="flex-1 bg-white dark:bg-black">
        <ScrollView contentContainerClassName="gap-4 p-5">
          <View className="gap-1">
            <Text className="text-3xl font-bold text-zinc-900 dark:text-white">NativeWind v5</Text>
            <Text className="text-base text-zinc-500 dark:text-zinc-400">Tailwind 4 through react-native-css</Text>
          </View>

          <View className="flex-row flex-wrap gap-2">
            <Text className="rounded-full bg-sky-100 px-3 py-1 text-sm font-medium text-sky-800 dark:bg-sky-900 dark:text-sky-100">sky</Text>
            <Text className="rounded-full bg-emerald-100 px-3 py-1 text-sm font-medium text-emerald-800 dark:bg-emerald-900 dark:text-emerald-100">emerald</Text>
            <Text className="rounded-full bg-amber-100 px-3 py-1 text-sm font-medium text-amber-800 dark:bg-amber-900 dark:text-amber-100">amber</Text>
            <Text className="rounded-full border border-zinc-300 px-3 py-1 text-sm italic text-zinc-700 dark:border-zinc-600 dark:text-zinc-300">outline</Text>
          </View>

          <View className="gap-3 rounded-2xl bg-surface p-4">
            <Text className="text-lg font-semibold text-ink">CSS variables</Text>
            <View className="flex-row gap-3">
              <View className="h-12 flex-1 items-center justify-center rounded-xl bg-brand">
                <Text className="font-semibold text-white">theme</Text>
              </View>
              <View testID="vars-box" style={accent} className="h-12 flex-1 items-center justify-center rounded-xl bg-brand">
                <Text className="font-semibold text-white">vars()</Text>
              </View>
              <View className="h-12 flex-1 items-center justify-center rounded-xl bg-brand/40">
                <Text className="font-semibold text-ink">alpha</Text>
              </View>
            </View>
          </View>

          <View className="gap-3 rounded-2xl border border-zinc-200 p-4 dark:border-zinc-800">
            <Text className="text-lg font-semibold text-zinc-900 dark:text-white">Interop</Text>
            <View className="flex-row items-center gap-3">
              <Dot testID="dot" className="h-5 w-5 rounded-full text-rose-500 dark:text-rose-400" />
              <Dot className="h-5 w-5 rounded-md text-indigo-500 dark:text-indigo-400" />
              <Text className="text-sm text-zinc-600 dark:text-zinc-400">styled color to tint</Text>
            </View>
            <Meter
              testID="meter"
              value={64}
              trackClassName="h-2 overflow-hidden rounded-full bg-zinc-200 dark:bg-zinc-700"
              fillClassName="h-2 rounded-full bg-emerald-500"
            />
          </View>

          <TextInput
            className="rounded-xl border border-zinc-300 px-4 py-3 text-base text-zinc-900 dark:border-zinc-700 dark:text-white placeholder:text-zinc-400 dark:placeholder:text-zinc-500"
            placeholder="Placeholder"
          />

          <View className="flex-row items-center gap-4">
            <View
              testID="transition-box"
              className={`h-16 items-center justify-center rounded-2xl transition-all duration-300 ${on ? 'w-40 bg-violet-500' : 'w-24 bg-emerald-500'}`}
            >
              <Text className="font-semibold text-white">{on ? 'On' : 'Off'}</Text>
            </View>
            <View testID="spin-box" className={`h-10 w-10 rounded-lg bg-amber-400 ${spin ? 'animate-spin' : ''}`} />
          </View>

          <View className="flex-row gap-3">
            <Pressable onPress={() => setOn((v) => !v)} className="flex-1 items-center rounded-xl bg-zinc-900 py-3 active:opacity-60 dark:bg-white">
              <Text className="font-semibold text-white dark:text-zinc-900">Transition</Text>
            </Pressable>
            <Pressable onPress={() => setSpin((v) => !v)} className="flex-1 items-center rounded-xl bg-zinc-200 py-3 active:opacity-60 dark:bg-zinc-800">
              <Text className="font-semibold text-zinc-900 dark:text-white">Spin</Text>
            </Pressable>
          </View>
          <Pressable onPress={toggleColorScheme} className="items-center rounded-xl border border-zinc-300 py-3 dark:border-zinc-700">
            <Text className="font-medium text-zinc-900 dark:text-white">Theme: {colorScheme}</Text>
          </Pressable>
        </ScrollView>
      </SafeAreaView>
    </SafeAreaProvider>
  );
}
