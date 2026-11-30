# SwiftUI pull-to-refresh references

`idle.png` and `refreshing.png` come from the iPhone 18 Pro running iOS 27.2. The matching iPhone 17 Pro states for iOS 26.5 are in [the older reference set](../../swiftui-refresh-ios).

Build [the example](../../../../examples/swiftui-refresh) with `scripts/build-ios-sim.sh`, install it, then open it with the device's bound `agent-device` command. Capture idle at launch. For refreshing, run `gesture pan 201 130 0 690 2200` and capture after the scroll settles, while the spinner is still visible. Both captures use `screenshot --pixel-density 3 --normalize-status-bar`. Retake until the Dynamic Island is visible.

The iOS screenshots show the same 60⅓-point content shift while the handler waits on each release.
