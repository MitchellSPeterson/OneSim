# Correspondence on iOS 27.2

Captured in Expo Go 58.0.7 on iPhone 18 Pro with the pinned app in `examples/expo-communication`.
Each comparison uses the app screen after the named operation settles.

| State | Action from home | Expected result |
|---|---|---|
| home, home-dark | Open the app in each appearance | Correspondence |
| mail-unavailable | Mail → Availability | Mail unavailable |
| sms-unavailable | SMS → Availability | SMS unavailable |
| contacts-record | Contacts → Request → full access → Test contact | Atlas Example |
| calendar-event | Calendar → Request → full access → Test event | OneSim atlas review |
| speech-done | Speech → Speak | Reading complete |
| print-file | Print → To file | Pages · 1 |

The Oracle action produced [initial values](oracle-before.json) and [values after granting access](oracle-after.json).
The contact and event round trips create synthetic records, read them back, then delete them.
Both simulators returned false for mail and SMS availability. Use the OneSim simulation controls
to exercise composing, editing and cancelling a draft. A simulated send emits a guest event.

The [native captures](native/) document iOS behavior. OneSim provides its own permission, composer,
picker and print panels. Contacts requests first ask whether to continue, then offer full or limited access. The pixel comparisons cover app-owned results, and the guest tests exercise both decisions and dismissal.

The next contacts wrapper returned “Atlas” from its synthetic record. Expo Go's next calendar
wrapper reported `ERR_UNAVAILABLE` even though the raw optional native module exists. OneSim
runs the standalone calendar wrapper, which the Metro wire test exercises.
