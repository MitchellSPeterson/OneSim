# Browser and sharing fixtures

Captured in Expo Go 58.0.7 on iPhone 17 Pro running iOS 26.5, with the status bar normalized. Start the `examples/expo-web-share` app in light appearance.

| State | Action | App result |
|---|---|---|
| home | Launch | Ready |
| browser-cancel | Open browser, then Done | cancel |
| auth-cancel | Sign in, then Cancel | cancel |
| file-closed | Share file, then dismiss | File sheet closed |
| message-copied | Share message, then Copy | sharedAction |

The native browser, consent prompt and file sheet are recorded in `native/`. OneSim owns its browser and consent UI. More opens the native Apps list on both releases. Done returns to the pending share sheet.
