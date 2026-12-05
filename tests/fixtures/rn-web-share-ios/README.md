# Browser and sharing fixtures

Captured in Expo Go 58.0.7 on iPhone 17 Pro running iOS 26.5, with the status bar normalized. Start the `examples/expo-web-share` app in light appearance.

| State | Action | App result |
|---|---|---|
| home | Launch | Ready |
| browser-cancel | Open browser, then Done | cancel |
| auth-cancel | Sign in, then Cancel | cancel |
| file-share | Share file from a fresh launch | example · Text Document · 22 bytes |
| file-closed | Share file, then dismiss | File sheet closed |
| message-copied | Share message, then Copy | sharedAction |

Use Expo Go's dev menu to turn off **Tools button** before capture. Each light-mode screenshot includes the Dynamic Island. The settled file preview shows the title and size on both releases.

The native browser, consent prompt and Apps list are recorded in `native/`. OneSim uses its own browser, consent and Apps panels. The Apps list uses the same More → Done flow as iOS and preserves the pending share. Wire tests cover that flow and guest tests cover data URL items.
