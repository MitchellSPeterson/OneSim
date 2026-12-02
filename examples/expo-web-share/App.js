import React, { useState } from 'react';
import { View, Text, Pressable, Share } from 'react-native';
import * as Browser from 'expo-web-browser';
import * as AuthSession from 'expo-auth-session';
import * as Sharing from 'expo-sharing';
import { File, Paths } from 'expo-file-system';

const site = 'https://onesim.invalid';
export default function App() {
  const [result, setResult] = useState('Ready');
  const actions = {
    'Open browser': async () => (await Browser.openBrowserAsync(site)).type,
    'Sign in': async () => {
      const request = new AuthSession.AuthRequest({
        clientId: 'onesim-example', redirectUri: 'webshare://return',
      });
      const issuer = process.env.EXPO_PUBLIC_LOCAL_ISSUER;
      const discovery = issuer ? await AuthSession.fetchDiscoveryAsync(issuer) : { authorizationEndpoint: site + '/authorize' };
      const response = await request.promptAsync(discovery);
      if (response.type === 'success' && issuer) {
        const token = await AuthSession.exchangeCodeAsync({
          clientId: request.clientId, code: response.params.code, redirectUri: request.redirectUri,
          extraParams: { code_verifier: request.codeVerifier },
        }, discovery);
        return token.accessToken ? 'Signed in' : 'Token unavailable';
      }
      return response.type;
    },
    'Share file': async () => {
      const file = new File(Paths.cache, 'example.txt');
      file.write('OneSim sharing example');
      await Sharing.shareAsync(file.uri, { mimeType: 'text/plain' });
      return 'File sheet closed';
    },
    'Share message': async () => (await Share.share({ message: 'Hello from OneSim' })).action,
  };
  return <View style={{ flex: 1, backgroundColor: '#ffffff', paddingTop: 110, paddingHorizontal: 28 }}>
    <Text style={{ color: '#17263c', fontSize: 26, fontWeight: '600' }}>Browser and sharing</Text>
    {Object.entries(actions).map(([label, run]) =>
      <Pressable key={label} style={{ marginTop: 20 }} onPress={async () => {
        try { setResult(await run()); } catch (error) { setResult(error.message); }
      }}><Text style={{ color: '#155c88', fontSize: 18 }}>{label}</Text></Pressable>)}
    <Text style={{ marginTop: 32, color: '#17263c' }}>{result}</Text>
  </View>;
}
