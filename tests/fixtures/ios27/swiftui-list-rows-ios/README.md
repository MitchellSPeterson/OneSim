# SwiftUI list row and section modifier references

Captured from `examples/swiftui-list-rows` on the iPhone 18 Pro simulator running iOS 27.2 (1206 × 2622 px PNGs,
light appearance, Large Dynamic Type). The iOS 26.5 set (iPhone 17 Pro, `../../swiftui-list-rows-ios/`) is not
captured yet: the pinned 26.5 simulator was in use by another session.

Build the reference with:

```sh
scripts/build-ios-sim.sh examples/swiftui-list-rows target/ios/ListRows.app dev.onesim.list-rows
```

Install it on the pinned device and drive it through T3's agent-device. Start each capture with
`open dev.onesim.list-rows --relaunch` (after a `close`, so the status bar shows no back-link), tap the home row by
label (`press 'label="Rows"'`), and capture with `screenshot <state>.png --pixel-density 3 --normalize-status-bar`,
retaking until the Dynamic Island shows (pixel (603, 100) black).

| State | Actions after launch | Shows |
| --- | --- | --- |
| `rows` | Tap Rows | `.listRowBackground` (color, padded capsule, `nil`), `.listRowInsets` (zero, leading 60, `nil`, `.vertical` 24, `.leading` 0), `.headerProminence(.increased)` |
| `separators` | Tap Separators | `.listRowSeparator` per edge, `.listRowSeparatorTint` precedence, `.listSectionSeparator(.visible)` in an inset-grouped list |
| `plain` | Tap Plain | Section and row separators in a plain list |
| `spacing` | Tap Spacing | `.listRowSpacing(8)`, `.listSectionSpacing(.compact)` on the list, custom 40 and 10 on sections |
| `tall` | Tap Tall | `\.defaultMinListRowHeight` 80 (the header shows the default, 52) |
| `short` | Tap Short | `\.defaultMinListRowHeight` 20: rows shrink to their content and 15 pt padding |
| `edit-active` | Tap Edit, then the Edit button at (200, 582) | `.deleteDisabled` (Ben: no delete control), `.moveDisabled` (Chloe: no handle), `.sectionActions` |

Measured (points): a separator over a row background is translucent ((232, 187, 8) on yellow); compact section
spacing is 6; `.headerProminence(.increased)` headers are bold primary title 3 text. Probes not kept as states:
two modifiers of the same trait keep the innermost (`.listRowBackground(.yellow).listRowBackground(.green)` is
yellow); an explicit `.listSectionSpacing(.default)` next to custom or compact sections gives gaps between the two
values (40 then `.default`: 20; `.default` then 10: 22.3), which OneSim approximates with the larger value.
