import { useEffect, useState } from 'react';
import { Image, Linking, Pressable, ScrollView, StyleSheet, Text, View, useColorScheme } from 'react-native';
import { StatusBar } from 'expo-status-bar';
import * as DocumentPicker from 'expo-document-picker';
import * as ImagePicker from 'expo-image-picker';
import { AssetField, MediaType, Query } from 'expo-media-library';

function Choice({ label, onPress, fill, color }) {
  return (
    <Pressable accessibilityRole="button" accessibilityLabel={label} onPress={onPress} style={[styles.choice, { backgroundColor: fill }]}>
      <Text style={[styles.choiceText, { color }]}>{label}</Text>
    </Pressable>
  );
}

async function findFavoriteVideos() {
  const permission = await ImagePicker.requestMediaLibraryPermissionsAsync();
  if (!permission.granted) return { title: 'Media library access denied' };
  const videos = await new Query().eq(AssetField.MEDIA_TYPE, MediaType.VIDEO).eq(AssetField.IS_FAVORITE, true).exe();
  return { title: `${videos.length} favorite ${videos.length === 1 ? 'video' : 'videos'}` };
}

export default function App() {
  const dark = useColorScheme() === 'dark';
  const background = dark ? '#141820' : '#F3F5F9';
  const surface = dark ? '#252C3A' : '#FFFFFF';
  const foreground = dark ? '#F5F7FC' : '#172033';
  const secondary = dark ? '#BEC8DC' : '#4B5872';
  const accent = dark ? '#BBCDFF' : '#2147A8';
  const [result, setResult] = useState({ title: 'No selection' });

  useEffect(() => {
    const open = (url) => {
      const route = url?.split('?')[0];
      if (route?.endsWith('/--/favorite-videos')) run(findFavoriteVideos);
      if (route?.endsWith('/--/crop-photo')) run(() => choosePhoto(true));
    };
    Linking.getInitialURL().then(open);
    const subscription = Linking.addEventListener('url', ({ url }) => open(url));
    return () => subscription.remove();
  }, []);

  async function choosePhoto(allowsEditing = false) {
    const picked = await ImagePicker.launchImageLibraryAsync({ mediaTypes: ['images'], allowsEditing });
    if (picked.canceled) return { title: 'Photo selection cancelled' };
    const photo = picked.assets[0];
    return { title: 'Photo selected', detail: `${photo.width} × ${photo.height}`, photo: photo.uri };
  }

  async function chooseDocuments() {
    const picked = await DocumentPicker.getDocumentAsync({ type: 'text/*', multiple: true });
    if (picked.canceled) return { title: 'Document selection cancelled' };
    return { title: `${picked.assets.length} ${picked.assets.length === 1 ? 'document' : 'documents'} selected`, detail: picked.assets.map(({ name }) => name).join('\n') };
  }

  async function run(action) {
    try {
      setResult(await action());
    } catch (error) {
      setResult({ title: 'Could not finish', detail: error.message });
    }
  }

  return (
    <ScrollView style={{ backgroundColor: background }} contentContainerStyle={styles.body} contentInsetAdjustmentBehavior="never">
      <StatusBar style={dark ? 'light' : 'dark'} />
      <Text accessibilityRole="header" style={[styles.heading, { color: foreground }]}>Media and files</Text>
      <View style={styles.choices}>
        <Choice label="Choose photo" onPress={() => run(choosePhoto)} fill={surface} color={accent} />
        <Choice label="Choose documents" onPress={() => run(chooseDocuments)} fill={surface} color={accent} />
        <Choice label="Find favorite videos" onPress={() => run(findFavoriteVideos)} fill={surface} color={accent} />
      </View>
      <View style={[styles.result, { backgroundColor: surface }]}>
        <Text accessibilityRole="header" style={[styles.resultTitle, { color: foreground }]}>{result.title}</Text>
        {result.detail && <Text style={[styles.detail, { color: secondary }]}>{result.detail}</Text>}
        {result.photo && <Image accessibilityLabel="Selected photo" source={{ uri: result.photo }} style={styles.photo} resizeMode="contain" />}
      </View>
    </ScrollView>
  );
}

const styles = StyleSheet.create({
  body: { paddingTop: 92, paddingHorizontal: 24, paddingBottom: 28, gap: 24 },
  heading: { fontSize: 30, fontWeight: '700' },
  choices: { gap: 8 },
  choice: { minHeight: 52, borderRadius: 12, paddingHorizontal: 16, justifyContent: 'center' },
  choiceText: { fontSize: 16, fontWeight: '600' },
  result: { padding: 16, borderRadius: 12, gap: 8 },
  resultTitle: { fontSize: 18, fontWeight: '600' },
  detail: { fontSize: 16, lineHeight: 22 },
  photo: { width: 180, height: 120 },
});
