# SwiftUI guest: build, evaluation model and limits

OneSim ships its own Swift module named `SwiftUI` (`frameworks/swiftui/Sources/SwiftUI`). User code is unmodified.

## How `import SwiftUI` is redirected

`scripts/build-swift-app.sh` compiles our module to `target/swiftui-cache/SwiftUI.{swiftmodule,o}` and builds the app with:

```
swiftc -swift-version 5 -O [-parse-as-library] -module-name OneSimApp \
  -I target/swiftui-cache -I frameworks/swiftui/Sources/OneSimBridge \
  <app sources> [generated main.swift] target/swiftui-cache/SwiftUI.o target/release/libonesim_runtime.a -o <exe>
```

`-I` directories are searched before the SDK's frameworks, so our module wins; Apple's SwiftUI.framework is never loaded or linked
(`otool -L` shows only Foundation/CoreFoundation/libSystem/Swift runtime; `wire_test.sh` asserts this). `OneSimBridge` is a Clang
module exposing `crates/onesim-runtime/include/simcore_runtime.h`. The SwiftUI module is cached; it is rebuilt when any file under
`frameworks/swiftui/Sources` or the runtime header is newer than `SwiftUI.o`.

## Entry mechanisms

- `@main struct X: App { var body: some Scene { WindowGroup { RootView() } } }` - `App.main()` launches the first `WindowGroup`.
- No `@main`: pass `root_view` (3rd script arg); a `main.swift` calling `_onesimRun(RootView())` is generated.
- A user-supplied `main.swift` is used as is.

## Evaluation model

Views are walked into ViewNode JSON (docs/protocol.md B). Ids are structural paths (`0`, `0/1`, `0/1/0`; background `.../bg`).
`@State` lives in a registry keyed by `path#ViewType.label`; before a composite's `body` runs, its `@State` properties (found via
`Mirror`) are bound to their slot. Slots not touched in an evaluation are dropped. Button closures get incrementing u64 ids in a table
rebuilt every evaluation. After an action, if state changed, the whole root is re-evaluated and a tree with `version+1` is sent.
An `environment` message stores appearance/viewport and re-sends a tree.

## Supported API

Per-API status, with what is still missing: [README.md](README.md).

| Area | Supported |
|---|---|
| Protocols | `View`, `App`, `Scene`, `Never: View`, `@ViewBuilder` (up to 10 children, `if`/`if-else`, optionals), `@SceneBuilder` (any number of scenes, `if #available`), `Commands` / `@CommandsBuilder` (`CommandMenu`, `CommandGroup(before:/after:/replacing:)`, `CommandGroupPlacement`, `EmptyCommands`, the standard command sets) |
| Views | `Text(_:)`, `Text(verbatim:)`, `VStack`, `HStack`, `ZStack`, `Spacer(minLength:)`, `Button(_:role:action:)`, `Button(role:action:label:)` (`ButtonRole` `.cancel`/`.destructive`), `Text + Text` (with `Text.bold()`, `.font`, `.fontWeight`, `.foregroundColor`, `.foregroundStyle` per run), `Color`, `Rectangle`, `EmptyView`, `TupleView` |
| Colors | `Color(red:green:blue:opacity:)`, `Color(white:opacity:)`, `.red .green .blue .orange .yellow .purple .pink .gray .black .white .clear .primary .secondary .accentColor` |
| Layout types | `HorizontalAlignment`, `VerticalAlignment`, `Alignment`, `Edge`, `Edge.Set`, `VerticalEdge`, `SafeAreaRegions`, `ContentShapeKinds`, `CoordinateSpaceProtocol` (`NamedCoordinateSpace`, `LocalCoordinateSpace`, `GlobalCoordinateSpace`), `CGFloat` (Foundation) |
| Modifiers | `padding()`, `padding(_:)`, `padding(_ edges:, _ length:)`, `frame(width:height:alignment:)`, `frame(minWidth:maxWidth:minHeight:maxHeight:alignment:)` (`.infinity` -> `"inf"`), `foregroundColor`, `background(_ view)`, `cornerRadius`, `opacity`, `fixedSize`, `hidden`, `zIndex`, `position`, `aspectRatio` (both), `scaledToFit`, `scaledToFill`, `ignoresSafeArea`, `edgesIgnoringSafeArea`, `safeAreaInset` (vertical and horizontal edges), `safeAreaPadding` (all three), `contentShape` (both), `allowsHitTesting`, `border`, `coordinateSpace` (both). A color or other `ShapeStyle` background or overlay ignores the safe-area edges it touches (`ignoresSafeAreaEdges`, default all). Safe-area, layout and hit-testing rules: protocol section Z |
| State | `@State` (+ `$x` -> `Binding`), `Binding(get:set:)`, `.constant`, `Binding` dynamic-member (`$item.done`) and collection subscript (`$store.items[i]`) |
| Objects | `ObservableObject` (`objectWillChange` is a stub), `@Published` (any set/mutation marks dirty), `@StateObject` (slot in the state registry, autoclosure runs once), `@ObservedObject` (+ `$obj.prop` -> `Binding`) |
| Environment | `@Environment(\.colorScheme)`, `EnvironmentValues.colorScheme`, `ColorScheme`; follows `SIMCORE_APPEARANCE` and `environment` messages. `@Environment(\.dismiss)` (`DismissAction`, pops the enclosing `NavigationStack`), `@Environment(\.dynamicTypeSize)` (`DynamicTypeSize`, from launch and host environment updates, default `.large`). `@EnvironmentObject` + `.environmentObject(_:)`. `EnvironmentKey` + `EnvironmentValues` subscripts, `.environment(_:_:)`, `\.isEnabled` (follows `.disabled`), `\.horizontalSizeClass` / `\.verticalSizeClass` (`UserInterfaceSizeClass`, from the viewport), `\.openURL` (`OpenURLAction`), `\.scenePhase` (`ScenePhase`, always `.active`). `@Observable` (Observation, re-exported), `@Bindable`, `@Environment(Model.self)` + `.environment(_ object:)` |
| Navigation | `NavigationStack { }`, `NavigationLink(_:destination:)`, `NavigationLink(destination:label:)`, `navigationTitle`, `navigationBarTitleDisplayMode`, `NavigationLink(_:value:)`, `NavigationLink(value:label:)`, `.navigationDestination(for:destination:)`, `.navigationDestination(isPresented:destination:)`, `.navigationDestination(item:destination:)`, `NavigationStack(path:)` (`Binding<NavigationPath>` or a binding to a random-access, range-replaceable collection of hashable values), `NavigationPath` (`append`, `removeLast`, `count`, `isEmpty`) |
| Containers | `Group`, `List`, `List(data, rowContent:)` / `List(data, id:, rowContent:)` (Identifiable, key path, `Range<Int>`), `List(data, children:rowContent:)` / `List(data, id:children:rowContent:)`, `.listStyle(.automatic/.insetGrouped/.grouped/.plain/.inset/.sidebar)`, `Section(_:content:)`, `Section(content:)`, `Section(content:header:)`, `Section(content:footer:)`, `Section(content:header:footer:)`, `Section(header:footer:content:)`, `Section(_:isExpanded:content:)`, `Section(isExpanded:content:header:)`, `ForEach` (Range<Int>, `id:` key path, Identifiable; `DynamicViewContent`), `.onDelete(perform:)`, `.onMove(perform:)`, `.swipeActions(edge:allowsFullSwipe:content:)`, `EditButton`, `EditMode`, `\.editMode`, `remove(atOffsets:)`, `move(fromOffsets:toOffset:)`, `DisclosureGroup` (`isExpanded:`, title and label forms), `OutlineGroup` (data or root, `children:`), `OutlineSubgroupChildren`, `GroupBox` (title, label and label-less forms), `ControlGroup` (content, `content:label:`, title, `systemImage:`), `LabeledControlGroupContent`, `ContentUnavailableView` (label/description/actions, `title:systemImage:description:`, `.search`, `.search(text:)`), `Table(_:columns:)` with `TableColumn(_:value:)`, `TableColumn(_:content:)`, `TableColumn(_:value:comparator:)`, `@TableColumnBuilder`, `ScrollView(_ axes:)`, `Divider` |
| Controls | `Toggle(_:isOn:)`, `Stepper(_:value:in:step:)` (Strideable), `.buttonStyle(.automatic/.plain/.bordered/.borderedProminent)`, `.disabled(_:)` |
| Tabs | `TabView { }`, `TabView(selection:)` with `.tag(_:)`, `.tabItem { Label(_:systemImage:) }` / `.tabItem { Image(systemName:); Text(_:) }`, iOS 18 `Tab(_:systemImage:content:)` / `Tab(_:systemImage:value:content:)`, `.badge(_:)` (`Int`, `StringProtocol`, or plain text from `Text`). Pass `0` or an optional `nil` to hide the badge. `.tabViewStyle` accepts `.automatic`, `.tabBarOnly`, `.sidebarAdaptable` (iPhone tab bar), and `.page`. Page indices support `.page(indexDisplayMode:)` and `.indexViewStyle(.page(backgroundDisplayMode:))`. Bar styles evaluate the selected tab and preserve the other tabs' state. Page style evaluates all pages (protocol section J). |
| Text input | `TextField(_:text:prompt:axis:)`, `SecureField(_:text:prompt:)`, view-builder label variants, `TextEditor(text:)`, `.textFieldStyle` (automatic, plain, bordered, rounded border, custom), `.textInputBorderShape`, `.textEditorStyle` (automatic, plain, custom), `@FocusState` with `.focused(_:)` and `.focused(_:equals:)`, `.keyboardType`, `.textInputAutocapitalization`, `.autocorrectionDisabled` and their deprecated counterparts, `.textContentType`, `.onSubmit(of:_:)`, `.submitLabel`, `.submitScope` |
| Forms | `Form { }` (inset-grouped list), `.formStyle(.automatic/.grouped/.columns/custom FormStyle)`, `Form(_: FormStyleConfiguration)`, `LabeledContent(_:value:)`, `LabeledContent(_:value:format:)` (native targets), `LabeledContent(_:content:)`, `LabeledContent(content:label:)`, `LabeledContent(_: LabeledContentStyleConfiguration)`, `.labeledContentStyle`, `.groupBoxStyle`, `.disclosureGroupStyle`, `.controlGroupStyle(.automatic/.navigation/.menu/.compactMenu/.palette/custom)`, `Picker(_:selection:content:)` / `Picker(selection:content:label:)` with `.tag(_:)`, `.pickerStyle(.automatic/.menu/.segmented)`, `Slider(value:in:)`, `Slider(value:in:step:)` (+ `label:` variants; `BinaryFloatingPoint`), modern `Slider` initializers with `neutralValue:`, `enabledBounds:`, `currentValueLabel:`, `ticks:` or `tick:`, `ProgressView()`, `ProgressView(_:)`, `ProgressView(value:total:)`, `ProgressView(_:value:total:)`, `ProgressView(label:)` |
| Menus, links and control styles | `Menu(_:content:)`, `Menu(_:systemImage:content:)`, `Menu(content:label:)`, `Menu(content:label:primaryAction:)` and titled or system-image forms with `primaryAction:`, `Menu(_: MenuStyleConfiguration)`, `.menuStyle(.automatic/.button/.borderlessButton/custom MenuStyle)`, `Link(_:destination:)`, `Link(destination:label:)`, `OpenURLAction(handler:)` (`.handled`, `.discarded`, `.systemAction`, `.systemAction(_:)`), `@Environment(\.openURL)`, `.environment(\.openURL, _)`, `Button(_:systemImage:role:action:)`, `.buttonStyle(.borderless)`, `ButtonStyle` / `PrimitiveButtonStyle` (`makeBody(configuration:)`, `configuration.label`, `.role`, `.isPressed`, `.trigger()`), `.toggleStyle(.automatic/.switch/.button/custom ToggleStyle)`, `Toggle(_: ToggleStyleConfiguration)`, `.pickerStyle(.inline/.wheel/.navigationLink/.palette)`, `.labelsHidden()`, `Slider(value:in:label:minimumValueLabel:maximumValueLabel:onEditingChanged:)` (+ `step:` and `onEditingChanged:` on every slider init), `ProgressView(value:total:label:currentValueLabel:)`, `ProgressView(_: ProgressViewStyleConfiguration)`, `.progressViewStyle(.automatic/.linear/.circular/custom)`, `Gauge(value:in:label:)` (+ `currentValueLabel:`, `minimumValueLabel:maximumValueLabel:`), `.gaugeStyle(.automatic/.linearCapacity/.accessoryLinear/.accessoryLinearCapacity/.accessoryCircular/.accessoryCircularCapacity/custom GaugeStyle)` |
| Shapes/styles | `Shape` (custom `path(in:)`, `role`, `layoutDirectionBehavior`, `sizeThatFits`), `InsettableShape` (`inset(by:)`, `.strokeBorder`), `RoundedRectangularShape`, `ShapeView` (`FillShapeView`, `StrokeShapeView`, `StrokeBorderShapeView`, chainable `.fill`/`.stroke`/`.strokeBorder`), `Path` (builders, arcs, `description`/`init?(_:)`, `boundingRect`, `contains`, `trimmedPath`, `strokedPath`, boolean ops, `cgPath` on Apple platforms), `Rectangle`, `Circle`, `Ellipse`, `Capsule(style:)`, `RoundedRectangle(cornerRadius:/cornerSize:style:)`, `UnevenRoundedRectangle`, `ContainerRelativeShape`, `ConcentricRectangle` (with `Edge.Corner.Style`), `AnyShape`, `OffsetShape`/`.offset`, `RotatedShape`/`.rotation`, `ScaledShape`/`.scale`, `TransformedShape`/`.transform`, `.trim`, `.size`, `.stroke(style:/lineWidth:)` (shape), `.union`/`.intersection`/`.subtracting`/`.symmetricDifference`/`.lineIntersection`/`.lineSubtraction`, `.containerShape(_:)`, `StrokeStyle`, `FillStyle`, `RoundedCornerStyle`, `RectangleCornerRadii`, `RoundedRectangularShapeCorners`, `ProposedViewSize`, `ShapeRole`, `LayoutDirection`, `LayoutDirectionBehavior`, `ShapeStyle` (`Color`, `ForegroundStyle`, `.primary/.secondary/.tertiary`), `foregroundStyle`, `Color.opacity(_:)`. Protocol section N. |

| More modifiers | `font` (`Font` text styles, `.system(size:weight:design:)`), `fontWeight`, `bold`, `strikethrough`, `multilineTextAlignment`, `overlay` (both forms), `shadow` |

| Text styling | `kerning(_:)`, `tracking(_:)`, `baselineOffset(_:)`, `fontDesign(_:)`, `fontWidth(_:)`, `monospaced(_:)`, `monospacedDigit()`, `textScale(_:)`, `textCase(_:)`, `truncationMode(_:)`, `lineLimit` (count, `reservesSpace`, and ranges), `minimumScaleFactor(_:)`, `allowsTightening(_:)`, `underline(_:pattern:color:)`, `strikethrough(_:pattern:color:)`. A run's kerning and tracking add to the parent's. Protocol section O |

| Images | `renderingMode(_:)`, `symbolRenderingMode(_:)`, `symbolColorRenderingMode`, `symbolVariableValueMode`, `interpolation(_:)`, `antialiased(_:)`, `allowedDynamicRange`, `AsyncImage(url:)` (a file URL loads during the first evaluation; nil stays empty). Protocol section O |

| Lifecycle | `.onAppear`, `.onDisappear`, all three `.onChange` overloads, `.onOpenURL`. Native guests also provide `.task`, `.refreshable` and `@Environment(\.refresh)`. Apple Combine publishers work with `.onReceive`. Darwin guests can advertise and consume simulated activities with `.userActivity` and `.onContinueUserActivity`. |
| Scenes and app lifecycle | `WindowGroup` (`content:` and `makeContent:`, `id:`, a `LocalizedStringKey`, `Text` or string title, `for:` with `Binding<D?>`, `for:content:defaultValue:` with `Binding<D>`; `PresentedWindowContent`), `App` with `@State`/`@StateObject`/`@Environment`, custom `Scene`s with their own state, `Group { scenes }`. Scene modifiers: `.onChange(of:initial:_:)`, `.environment(_:_:)`, `.environment(_:)` (`@Observable`), `.environmentObject(_:)`, `.transformEnvironment(_:transform:)`, `.defaultAppStorage(_:)`, `.handlesExternalEvents(matching:)`, and the window-only `.defaultSize`, `.windowResizability`, `.restorationBehavior`, `.windowManagerRole`, `.windowToolbarLabelStyle`, `.persistentSystemOverlays`, `.commands`, `.commandsRemoved`, `.commandsReplaced`. `@Environment(\.scenePhase)` follows the host (`scene_phase`). `@UIApplicationDelegateAdaptor` with `UIApplicationDelegate`, `UIApplication.shared` (`applicationState`; `delegate` is SwiftUI's forwarding delegate, so `as? MyDelegate` is nil, as on iOS), the `UIApplication` lifecycle notifications. View `.transformEnvironment(_:transform:)` and `.defaultAppStorage(_:)` |
| Gestures | `TapGesture(count:)`, `SpatialTapGesture(count:coordinateSpace:)`, `LongPressGesture(minimumDuration:maximumDistance:)`, `DragGesture(minimumDistance:coordinateSpace:)`, `MagnifyGesture(minimumScaleDelta:)`, `RotateGesture(minimumAngleDelta:)`, deprecated `MagnificationGesture` / `RotationGesture`, `SimultaneousGesture` / `SequenceGesture` / `ExclusiveGesture` (+ `simultaneously(with:)`, `sequenced(before:)`, `exclusively(before:)`), `AnyGesture`, custom `Gesture` bodies, `onChanged`, `onEnded`, `map`, `updating(_:body:)` (`GestureStateGesture`), `@GestureState` (`wrappedValue:`, `reset:`), `.gesture(_:including:)`, `.gesture(_:isEnabled:)`, `.simultaneousGesture`, `.highPriorityGesture`, `GestureMask`, `.onTapGesture(count:perform:)`, `.onTapGesture(count:coordinateSpace:perform:)`, `.onLongPressGesture(minimumDuration:maximumDistance:perform:onPressingChanged:)` (and `pressing:perform:`), `.offset(_:)` / `.offset(x:y:)`; `Angle`, `UnitPoint`, `CoordinateSpace` (`.local`, `.global`, `.named`), `Transaction`. Protocol section L. |
| Storage | `@AppStorage("key")` (and `store:`) and `@SceneStorage("key")` for Bool/Int/Double/String and `RawRepresentable` (String/Int raw), `$x` -> `Binding`; `@ScaledMetric` (`relativeTo:` a `Font.TextStyle`) |
| Lazy containers | `LazyVStack`, `LazyHStack` (`alignment:spacing:pinnedViews:content:`; children are built eagerly; section headers pin, footers do not), `LazyVGrid`, `LazyHGrid` (eager; `pinnedViews` ignored), `PinnedScrollableViews`, `GridItem` (`.fixed`, `.flexible`, `.adaptive`) |
| Grids and fitting | `Grid(alignment:horizontalSpacing:verticalSpacing:)`, `GridRow`, `.gridCellColumns(_:)`. Columns size to their cells (default spacing 8). `ViewThatFits` builds every child and shows the first that fits |
| Geometry | `GeometryReader`, `GeometryProxy` (`size`, `safeAreaInsets`, `frame(in:)`), `EdgeInsets`. One correction pass. `safeAreaInsets` are the device insets from `SIMCORE_INSETS`. `frame(in: .local)` is the origin, `.global` the host screen frame, and a named space (`frame(in:)` with `CoordinateSpace` or `some CoordinateSpaceProtocol`, `bounds(of:)`) relative to the nearest enclosing `.coordinateSpace` |
| Scroll targets | `ScrollViewReader`, `ScrollViewProxy.scrollTo` (unit-point anchor, no animation), `.id` (names a view for `scrollTo`; does not reset `@State`), `.scrollPosition(id:)` (`String` and `Int`; written back when scrolling settles), `.scrollTargetBehavior` (`.paging`, `.viewAligned`), `.scrollTargetLayout`, `.scrollIndicators` (never drawn), `.contentMargins` (length and edges on `ScrollView`), `ScrollIndicatorVisibility`, `PagingScrollTargetBehavior`, `ViewAlignedScrollTargetBehavior`, `AnyScrollTargetBehavior`. Protocol section M |
| Liquid Glass (iOS 26) | `Glass` (`.regular .clear .identity`, `.tint(_:)`, `.interactive(_:)`), `GlassEffectTransition` (`.matchedGeometry`, `.materialize`, `.identity`), `.glassEffect(_:in:isEnabled:)`, `.glassEffectID(_:in:)`, `.glassEffectUnion(id:namespace:)`, `.glassEffectTransition(_:)`, `GlassEffectContainer(spacing:content:)`, `.buttonStyle(.glass)`, `.buttonStyle(.glassProminent)`. Emitted per docs/protocol.md F. |
| SF Symbols | `Image(systemName:)`, `.resizable()`, `.scaledToFit()`, `.scaledToFill()`, `.aspectRatio(contentMode:)`, `.imageScale(_:)`, `Label(_:systemImage:)`, `Label(title:icon:)`, `Font.weight(_:)` / `Font.bold()` on any `Font` |
| Control and label styling | `.labelStyle` (`automatic`, `titleAndIcon`, `iconOnly`, `titleOnly`, custom `LabelStyle` with `LabelStyleConfiguration`, `Label(_ configuration:)`), `.labelsVisibility`, `.controlSize` / `ControlSize` / `\.controlSize`, `.buttonBorderShape` / `ButtonBorderShape`, `.menuIndicator` / `\.menuIndicatorVisibility`, `.help` (accessibility hint), `.textSelection` (`TextSelectability`; long press, Copy), `.preferredColorScheme` (whole window), `.redacted` / `.unredacted` / `.privacySensitive`, `.symbolVariant` (adds to `\.symbolVariants`), `.symbolEffect` (resting state only; Symbols framework types declared here), `.sensoryFeedback` (all four overloads; `module.called` events). Limits: `docs/compatibility/swiftui/view-modifiers.md`. |
| Animation & transitions | `Animation` (`.default`, `.linear`, `.easeIn`, `.easeOut`, `.easeInOut`, `.timingCurve`, `.spring`, `.interactiveSpring`, `.interpolatingSpring`, `.smooth`, `.snappy`, `.bouncy`, `.delay`, `.speed`, `.repeatCount`, `.repeatForever`, `CustomAnimation`), `Spring`, `UnitCurve`, `Transaction` (`animation`, `disablesAnimations`, `isContinuous`, `tracksVelocity`, `TransactionKey`, `addAnimationCompletion`), `withAnimation` (+ `completion:`), `withTransaction`, `.animation(_:value:)`, `.animation(_:)`, `.transaction`, `Transition`, `AnyTransition` (`.identity`, `.opacity`, `.scale`, `.slide`, `.move`, `.offset`, `.push`, `.blurReplace`, `.asymmetric`, `.combined`, `.animation`), `.transition`, `@Namespace`, `MatchedGeometryProperties`, `.matchedGeometryEffect`, `ContentTransition` (`.identity`, `.interpolate`, `.opacity`, `.numericText`, `.symbolEffect`), `.contentTransition`, `PhaseAnimator` / `.phaseAnimator`, `KeyframeAnimator` / `.keyframeAnimator` (`KeyframeTimeline`, `KeyframeTrack`, `LinearKeyframe`, `CubicKeyframe`, `SpringKeyframe`, `MoveKeyframe`), `TimelineView` (`PeriodicTimelineSchedule`, `AnimationTimelineSchedule`, `EveryMinuteTimelineSchedule`, `ExplicitTimelineSchedule`), `PlaceholderContentView`, `Animatable`, `VectorArithmetic`, `AnimatablePair`, `EmptyAnimatableData`. Protocol section P. |

### Navigation, lists, input

`NavigationStack` keeps its path in the state registry. Only the top screen is evaluated and emitted as `navigation` (title and
display mode lifted from the screen's `navigationTitle` / `navigationBarTitleDisplayMode`, which is stripped from the modifiers;
`back` pops, labelled with the previous screen's title or "Back"). The root is at `<stack>/0`, pushed screens at `<stack>/s<depth>`,
so `@State` persists while a screen is on the stack (hidden screens' slots are kept alive) and is dropped when popped.
`List`/`Section`/`ForEach`/`if` flatten into `list` sections and rows; `ForEach` puts the element id in the path.
`disabled` and `buttonStyle` are evaluation-context values (not wire modifiers): disabled buttons/toggles/steppers emit
`disabled: true` and action `0` (never registered). Text controls allocate a `field` id per evaluation. A version-gated
`text_input` message sets the bound String via `simcore_text_cb`. Focus and submit callbacks use the same action
mechanism as buttons. Return runs the submit action if one is registered. Otherwise, Return inserts a newline in multiline controls. `Slider` uses `text_input` for both values and drag phases. The guest clamps to enabled bounds and snaps stepped values.
A `Picker` registers one action per tagged option (protocol section I).

`NavigationView { ... }` uses a compact stack. `NavigationSplitView` supports two or three columns with
`preferredCompactColumn:` as an optional binding. The visible column has its own stack and keeps its state
when hidden. Back writes the previous column to the binding. Regular-width layout, split visibility changes,
and selection-driven column routing are pending.

`.toolbar` accepts view content and `ToolbarContent` builders. `ToolbarItem` and `ToolbarItemGroup`
place content at the top leading edge, principal position, top trailing edge, or bottom of the navigation
container. `.toolbarVisibility`, `.toolbarBackground`, and `.toolbarBackgroundVisibility` control the
navigation and bottom bars. `.toolbarTitleDisplayMode` supports inline and large titles.
`.toolbarTitleMenu` opens a menu from the title. Toolbar customization, overflow, keyboard and tab bar
placements, and automatic title-mode inheritance are pending.

`.searchable(text:placement:prompt:)` and its `isPresented:` overload add a search drawer to navigation
chrome. The active field binds its text and supplies `\.isSearching` and `\.dismissSearch` to descendants.
Dismissing clears the query and ends presentation. Token and suggestion overloads, localized resources,
and placement-specific behavior outside the drawer are pending.

### Forms and containers

Lists and forms (protocol section T):

- `.listStyle` picks the `list` style. `.automatic` and every grouped `Form` are inset grouped. Section headers and
  footers may be any view; a text-only one is sent as text and drawn in the list's header or footer style.
  `Section(_:isExpanded:)` sends no rows while collapsed, and its header toggles the binding.
- Each NavigationStack screen, and the root, has its own `\.editMode`, unless an ancestor sets it with
  `.environment(\.editMode, _)`. `EditButton` toggles it (Edit / Done). While editing, rows from a `ForEach` with
  `.onDelete` get a delete control (it opens the row's Delete action) and rows with `.onMove` a reorder handle; a drag
  on the handle moves the element by whole rows of the dragged row's height. Swipe actions are off while editing.
- `.swipeActions` collects buttons per edge, outermost first (several modifiers on one edge add up). Without
  trailing actions, `.onDelete` supplies a Delete action. A horizontal drag moves the row, opens an edge past 30 pt,
  and runs the outermost action past 55% of the row's width when `allowsFullSwipe`. A tap on an open row, an
  action, or opening another row closes it. Vertical drags scroll the list. On a row holding a `Button` or
  `NavigationLink`, a tap runs the control and a horizontal drag swipes the row. A disabled list or `ForEach` has no
  delete control action, Delete action, reorder or swipe.
- `DisclosureGroup` in a list is a row with a chevron; its content rows follow, indented 20 pt. Elsewhere it is an
  accent button above its content. Without `isExpanded:` it keeps its own state. `OutlineGroup` and
  `List(_:children:)` nest disclosure groups per element.
- `.formStyle(.columns)` lays labels (trailing-aligned) beside their controls and section headers over the controls,
  centred in the screen when it fits; a `Toggle` puts its label on the left and its switch on the right.
- Custom `FormStyle`, `LabeledContentStyle`, `DisclosureGroupStyle`, `GroupBoxStyle` and `ControlGroupStyle` get their
  configurations; `Form(configuration)`, `LabeledContent(configuration)`, `DisclosureGroup(configuration)`,
  `GroupBox(configuration)` and `ControlGroup(configuration)` draw the automatic look inside one. `.menu` and
  `.compactMenu` control groups are menus labelled by the group's label (or "…").
- `Table` shows its first column as a plain list, as on every iPhone (compact width). Column headers, sorting,
  selection, `TableRow` / row builders and multi-column layouts (regular width) are not implemented.

- Row and section traits (`.listRowBackground`, `.listRowInsets`, `.listRowSeparator`, `.listRowSeparatorTint`,
  `.listSectionSeparator`, `.deleteDisabled`, `.moveDisabled`) apply to every row a `ForEach`, `Group` or `Section`
  flattens to; the innermost modifier wins, as on iOS. A trait inside a row's content is not the row's (unless that
  content is the row's only child of the same kind, which shares its id). `.listRowSpacing`, `.listSectionSpacing`,
  `.headerProminence` and `\.defaultMinListRowHeight` are environment values read by the list and its sections.
  `.sectionActions` adds its content as rows at the end of the section. `.sectionActions` on `TabContent` is not
  implemented.

Limits: list selection (`List(selection:)`), `.listSectionSeparatorTint`, `.listSectionMargins`, `onInsert`, swipe-action icons
other than a `Label`'s symbol beside its title, and the reorder drag's live shuffling of the other rows are gaps.
The drag lands on whole rows of the dragged row's height.

### Date and color selection

- `DatePicker(selection:displayedComponents:label:)` takes a `Binding<Date>`, an optional closed or one-sided
  inclusive range, and the `.date` and `.hourAndMinute` components. Use a string title in place of the label closure.
  `.datePickerStyle(_ :)` accepts `.automatic`, `.compact`, `.graphical`, `.wheel`, and custom `DatePickerStyle`
  implementations. A custom style can reuse the selection, label and bounds through `DatePicker(configuration)`.
- `MultiDatePicker(selection:label:)` takes a `Binding<Set<DateComponents>>`. Its range overloads take a
  half-open range, an inclusive lower bound or an exclusive upper bound. A tap toggles a Gregorian civil day.
- `ColorPicker(selection:supportsOpacity:label:)` takes a `Binding<Color>`, or a `Binding<CGColor>` on native targets.
  Grid, spectrum, RGB, hex, opacity and session favorites update the binding. `supportsOpacity: false` hides
  the opacity control and writes opaque colors.

The pickers use `\.calendar`, `\.timeZone` and `\.locale`. Calendar arithmetic is Gregorian. Native guests
use Foundation locale formatting and time zones. WASI uses English text and fixed GMT offsets.
Localized title-key and title-resource overloads, wheel momentum, the eyedropper, and persistent color
favorites are incomplete. Calendar width still follows the viewport in layouts with narrower parents.

### Presentation

- `.alert(_:isPresented:actions:message:)`, `.alert(_:isPresented:actions:)` (no actions: an OK button), `.alert(_:isPresented:presenting:actions:message:)` / `presenting:actions:`.
- `.confirmationDialog(_:isPresented:titleVisibility:actions:message:)`, without `message`, and the `presenting:` forms (rendered as the iPhone popover; a Cancel is added when the app has none, and tapping outside cancels).
- `.sheet(isPresented:onDismiss:content:)`, `.sheet(item:onDismiss:content:)`, `.fullScreenCover(isPresented:onDismiss:content:)`, `.fullScreenCover(item:onDismiss:content:)`.
- `.presentationDetents(_:)` (`.medium`, `.large`, `.fraction(_:)`, `.height(_:)`; starts at the smallest), `.presentationDragIndicator(_:)`, `.interactiveDismissDisabled(_:)`; `Visibility`.
- Sheets and covers can present further sheets/alerts (a stack). `@Environment(\.dismiss)` inside a sheet or cover clears its binding (a pushed screen inside it is popped first). `onDismiss` runs whenever the presentation goes away: `dismiss()`, a swipe, or app code clearing the binding.
- `.popover(isPresented:attachmentAnchor:arrowEdge:content:)` and `.popover(item:…)`: a sheet on iPhone, or with `.presentationCompactAdaptation(.popover)` / `.none` a glass bubble whose arrow points at the attachment anchor (`.rect(.bounds)`, `.rect(.rect(_:))`, `.point(_:)`); `.fullScreenCover` / `.sheet` adaptations switch kinds. A tap outside the bubble dismisses it.
- `.presentationBackground(_:)` / `(alignment:content:)`, `.presentationCornerRadius(_:)`, `.presentationBackgroundInteraction(_:)` (no dim and a live screen below up through the detent), `.presentationContentInteraction(_:)`; `.presentationSizing(_:)` and `.presentationPlacement(_:)` compile and, as on iPhone, change nothing. Presentation modifiers work on any view of the presented content.
- `.contextMenu(menuItems:)`, `(menuItems:preview:)`, the deprecated `contextMenu(_: ContextMenu?)` and `(forSelectionType:menu:primaryAction:)` (per `ForEach` row of the selection type). A 0.5 s long press opens it; a `Button` it is attached to still taps.
- `ShareLink` (every initializer) opens the share sheet for text or links; Copy puts the items' text on the pasteboard, other activities report a `module.called` event. `PasteButton(payloadType:onPaste:)` and `PasteButton(supportedContentTypes:…)` paste it through the type's transfer representations (CoreTransferable is declared in the module: Proxy, Codable, Data and File representations). The pasteboard follows the host clipboard in `onesim window` and the browser clipboard on the web; `--pasteboard TEXT` fixes it (protocol section W).
- Swipe: a sheet follows a downward drag (dismisses past 25% of the way down, settles at the nearest detent otherwise) and an upward drag expands it; content scrolls first at the largest detent. See protocol section G for the gesture rules.

Presented content is evaluated in place (a sheet's `@State` lives at `<view path>/sheet` only while shown) and hoisted by the runtime above the whole tree as a `presentation` node (protocol section G). Any `Button` inside alert/dialog actions dismisses it after its own action. `Button(_:role:action:)` takes `ButtonRole` `.cancel` / `.destructive`.

Limits: no animations (settled states only; the sheet snaps to its detent on release; context menus appear without the lift), no `dialogSeverity`, `alert` with text fields or `Text` titles, or `inspector`. Image and file items share their text form only. Presented content is hoisted above the whole screen, not just its presenting view. The popover points at the first text of the view the dialog is attached to. `Text` runs carry kerning, tracking, baseline offset, font design and width, and underline or strikethrough pattern and color. A concatenation's line height follows its largest run. `Text` is still `String` only.

## Other Apple frameworks

SwiftUI apps reach for more than `SwiftUI`. Each of these will be reimplemented in Swift the same way, so `import <Framework>` compiles unchanged ([roadmap](../../roadmap.md#apple-frameworks-beyond-swiftui)).

| Framework | Status |
|---|---|
| Charts | planned |
| SpriteKit | planned |
| SceneKit | planned |
| RealityKit | planned |
| ARKit | planned |
| MapKit | planned |
| StoreKit | planned |
| MusicKit | planned |
| PencilKit | planned |
| WidgetKit | planned |
| UIKit | planned |
| CoreGraphics | re-exported by `SwiftUI` on macOS (`CGFloat`, `CGPoint`, `CGSize`); stand-ins on the web build |
| Metal | planned |
| Vision | planned |

## Known limitations

- Text input: edits append at the caret at the end of the string. The coverage rows list gaps in field and editor overloads, styles, and keyboard behavior.
- Form controls (protocol section I): picker options are the tagged children's first text (no images in options). The menu is a static card (no open animation, no scroll for long lists). `Slider` takes tint and tracks the finger during a drag. It calls `onEditingChanged` once on the first movement and once at end or cancellation. Modern slider initializers add neutral fill, enabled bounds, and custom or stepped marks. `ProgressView()` draws one static spinner frame. `LabeledContent` styles its content `.secondary` (also non-text content), no `labeledContentStyle`. `Form` has no `formStyle`.
- Controls (protocol section Q): custom styles (`ButtonStyle`, `PrimitiveButtonStyle`, `ToggleStyle`, `ProgressViewStyle`, `GaugeStyle`, `MenuStyle`) are evaluated in place of the control with that style cleared, so the controls in their body draw unstyled. `ButtonStyleConfiguration.isPressed` is always false and `ToggleStyleConfiguration.isMixed` always false. `.palette` pickers draw as segmented controls (their look outside a menu); `.inline` is checkmark rows inside a `List`/`Form` (no label row) and a wheel elsewhere; `.navigationLink` without a `NavigationStack` is a menu picker; a wheel shows the selection and three rows each side and selects the row you tap (no spinning), so further options take several taps. No `.tabs` picker style. A `Menu` opens on a tap and its items are its buttons (text, first symbol, destructive role, dimmed when disabled), toggles (a checkmark when on) and pickers (their options inline between separators); a custom `ButtonStyle` does not style a `Menu`'s label (built-in styles do); a `Divider` or `Section` puts a separator between items (no section headers); a nested `Menu` opens its own card; a menu with `primaryAction` runs it on tap and opens the menu on hold. `NavigationLink` outside a `List`/`Form` is an ordinary accent button (the chevron row only inside lists). `Link` runs `\.openURL`; the system action is reported as a `module.called` event (there is no browser), and on the web build a `Link` does nothing. `.circular` progress is always the spinner, as on iOS; `.linear` without a value also draws the spinner. Gauges have no `markedValueLabels` and accessory styles draw in the primary color (no `tint`).
- Images: SF Symbols and a bitmap file (`AsyncImage` sends `bitmap`). The default symbol is a monochrome mask tinted with the foreground. Hierarchical, palette, multicolor, and gradient are AppKit color bitmaps; the Phosphor fallback stays a mask. Palette is the foreground at full, 0.6, and 0.3 alpha. `symbolVariableValueMode` has no variable value. `allowedDynamicRange` is parsed and drawn in standard range. No `Image("asset")`, `symbolVariant`, or `Image(uiImage:)`. `AsyncImage` loads a file URL during the first evaluation; HTTP arrives on a later frame. The completion updates the guest on the main queue. The transaction is ignored, and the iOS 27 `URLRequest` initializers are omitted. A nil URL is an empty view. `aspectRatio` without a ratio on a resizable image keeps the image's own ratio;
  `scaledToFill` crops to the proposed size. A `Label` inside a list row forces its icon to `imageScale(.large)`.
- Text styling (protocol section O): kerning and tracking both add point spacing to the fitted tracking. A positive `baselineOffset` lengthens the line downward and leaves the glyphs at the top. `fontDesign` uses `.New York`, `.SF NS Rounded`, or `.SF NS Mono` when that family is installed. Condensed `fontWidth` is 0.80 of the standard face and compressed is 0.70; expanded stays the standard face. `textScale(.secondary)` draws glyphs at 0.86 of the current size inside the unscaled line box. `allowsTightening` pulls tracking by up to 5% of the point size, then `minimumScaleFactor` scales, then truncation. `textCase` folds the stored label. `Font.Width` statics are -0.3, -0.2, 0, and 0.3.

- Liquid Glass: `GlassEffectContainer` merges sibling shapes within `spacing` via `smin` metaball unions, `.glassEffectID`/`.glassEffectUnion`/`.glassEffectTransition` morph/materialize across frames, `interactive` renders live press bounce and touch-point shimmer, and ellipses use an exact ellipse SDF.

- Shapes and paths (protocol section N): custom `Shape.path(in:)` is evaluated by the guest after the host reports laid-out bounds via `layout`; `Shape.sizeThatFits(_:)` probes fixed, square, aspect-ratio and ideal sizes (general proposal-dependent formulas fall back to greedy). `.containerShape(_:)` supports built-in `InsettableShape` / `RoundedRectangularShape` containers (custom or transformed containers fall back to `Rectangle`). `ContainerRelativeShape` and `ConcentricRectangle` resolve concentrically against the enclosing `.containerShape`; uncontained `ConcentricRectangle` has no device display-bezel radius, and `.inset(by:)` or shape combinators on them fall back to `path(in:)`. `Shape.layoutDirectionBehavior` mirrors when RTL, though the host layout direction is currently fixed to LTR.

- Dynamic Type is a host setting (`--dynamic-type`) that scales text styles. `@Environment(\.dynamicTypeSize)` follows host environment messages, including the web demo's `setDynamicType`. Native session size remains fixed at `create_session`.
- A prepopulated navigation path resolves its values using destinations registered on the preceding screens. A value link without a matching destination leaves the stack unchanged and logs a warning to stderr. Destination-style links and binding-driven destinations sit above the bound path. A value link on one of those screens pushes another screen above the path. Back and `dismiss` write `false` to Boolean destinations and `nil` to item destinations. Clearing a destination binding removes that screen and its descendants. Replacing an item starts a fresh destination for the new value.
- `onChange` values must be `Equatable`; the last value is kept per structural path and compared after each evaluation pass (callbacks run after `onAppear`; if they dirty state the root re-evaluates, within the same 8-pass cap). A view that leaves the tree forgets its value, so `initial: false` does not fire when it returns.
- `onTapGesture` with `count: 1` outside an enclosing gesture emits a plain-style `button` node (the host's button hit testing, no accent tint): it behaves as a button for accessibility and swallows taps meant for an enclosing button/row. Other counts, enclosed taps, and the `coordinateSpace:` form are gestures.
- Native `.task` actions use Swift concurrency and real elapsed time. They run once per attached modifier, restart on a changed `Equatable` ID, and receive cooperative cancellation on removal. The main event loop submits changes while waiting for the next host message. Host `wait` advances the render clock. Swift `Task.sleep` still uses its Swift clock. List rows evaluated outside the viewport stay attached until they leave the tree.
- Native `.refreshable` supplies a scoped `RefreshAction?`. Calling it directly awaits the handler. A pull on a vertical list or scroll view keeps the indicator active while its handler runs. The WASI build has no guest async event loop for these modifiers.
- `.onReceive` is available with Apple Combine. The guest retains the subscription across reevaluations and calls the latest handler. A different reference, an unequal publisher value, a different publisher type, or a different structural view identity replaces the subscription. Use a new keyed `ForEach` element or a separate conditional branch to replace an opaque publisher with another value of the same type. Removing the modifier cancels the subscription. The Darwin user-activity modifiers report local advertisements and consume simulated continuations (protocol section Y).

- Gestures (protocol section L): multi-tap recognition waits 350 ms between taps and uses a 45 pt distance. Taps nested in simultaneous or sequence composition do not retain the session across taps. `SpatialEventGesture` reports touch points and cancellation. Point order supplies identity. The wire does not supply pointer kinds, modifiers or device poses. A named space (`CoordinateSpace.named`, `NamedCoordinateSpace`) is the nearest enclosing `.coordinateSpace` (protocol section Z), else the screen. `Transaction` carries no animation (animations are not simulated) and `resetTransaction` is ignored. `onChanged` does not require `Equatable` values. A parent's gesture covers its subviews moved by `.offset` only within the parent's frame of the moved child. The native window and the web page have one finger: pinch and rotate come from the API/CLI (`pinch`, `rotate` pointer kinds). Hit testing (protocol section Z): visible content takes touches for its interactive ancestors and hides what lies under it; a gesture view is hit only through its content or `.contentShape`; `.allowsHitTesting(false)` passes touches through. Only `.interaction` content shapes change hit testing. A tap-only `onTapGesture` without a content shape stays a plain button hit by its whole frame.
- `@AppStorage` uses `UserDefaults.standard` (persisted, per process name) on the native build and an in-memory store on the web/WASI build (an in-memory `UserDefaults` there, suites included); a `store:` or `.defaultAppStorage` in scope is fixed when the owning view's body runs; no optional or `URL`/`Data`/`Date` values, and changes made outside the wrapper (other `UserDefaults` writes) show up on the next evaluation only. `@SceneStorage` keeps one value per key for the session in memory (one scene); it is not restored after a relaunch.
- `@Observable` objects: every property read while the tree is evaluated is tracked (Observation's `withObservationTracking`); the next change to any of them re-evaluates the whole root. `.environment(\.colorScheme, _)` changes guest reads but not host appearance. Text, image scale and background style overrides also pass their existing modifiers to the renderer; `\.isEnabled` disables controls like `.disabled`. `\.openURL` without a handler (or a handler returning `.systemAction`) sends the guest event `module.called` `{"module":"OpenURLAction","method":"openURL","args":[url]}` and calls the completion with `true`; nothing opens and `scenePhase` stays `.active`. `OpenURLAction` needs Foundation's `URL`, so it is missing from the web build. `@ScaledMetric` uses Apple's Dynamic Type point sizes for its text style and follows `\.dynamicTypeSize`.
- Tabs: `.sidebarAdaptable` renders the compact iPhone tab bar and `isTabViewSidebarAvailable` returns `false`. Tablet and desktop sidebar layouts, custom styles, `TabSection`, search tabs, tab bar minimization, bottom accessories and customization are unsupported. Reselecting a tab preserves its navigation stack. Page changes snap on release or when the binding changes. Page indices support tapping individual dots. Dragging across dots and the `.interactive` background are unsupported. Badges render as plain text on tab items. List badges and localized resource overloads are unsupported.
- Lazy stacks, grids, geometry and scroll targets (protocol section M): `LazyVStack` and `LazyHStack` build every child. Section headers pin inside a scroll view; section footers do not. `LazyVGrid` and `LazyHGrid` build every child and ignore `pinnedViews`. `Grid` sizes columns to their cells and does not stretch them; default spacing is 8. `ViewThatFits` builds every child and shows the first that fits. `GeometryReader` gets one correction pass: `safeAreaInsets` are the device insets from `SIMCORE_INSETS` (leading and trailing stay 0), `frame(in: .local)` is the origin, and `.global` and a named space are the host screen frame. Scroll indicators are never drawn, including `.visible` and `showsIndicators: true`. `.scrollTargetBehavior` recognizes `.paging` and `.viewAligned`; a custom `updateTarget` is not called, `ViewAlignedScrollTargetBehavior.limitBehavior` is ignored. `AnyScrollTargetBehavior` preserves built-in modes through nested wrappers and a mutable `base`. `.contentMargins` applies its length to the given edges of a `ScrollView` only; `ContentMarginPlacement` does not change the insets. `.scrollPosition(id:)` is the iOS 17 binding for `String` and `Int`, written back when the scroll settles. `.id` names a view for `scrollTo` and does not reset `@State`. `ScrollViewProxy.scrollTo` takes a unit-point anchor and does not animate.
- A modifier on a multi-child `Group` applies to each child, as in SwiftUI (other multi-root views are still wrapped in a vstack).
- `onAppear`/`onDisappear` fire per structural path after the evaluation pass (a screen covered by a push disappears, and appears again on pop); if they dirty state the root is re-evaluated, at most 8 times, before the tree is sent. `@EnvironmentObject`/`@Environment` are snapshotted when a view's `body` runs.
- Animation & transitions (protocol section P): `onesim_render::Animator` interpolates `bounds`, `opacity`, `fill`, `stroke`, `radius`, and text/symbol/glyph colors on the host; `PhaseAnimator`, `KeyframeAnimator`, `TimelineView`, and `withAnimation` completion callbacks advance via guest `schedule` / host `tick` messages (CLI `--wait MS`). Custom `Transition` bodies extract `opacity` and `offset`; `AnyTransition.modifier(active:identity:)` is not implemented. `BlurReplaceTransition` animates opacity, scale and Gaussian blur on the whole subtree. `CustomAnimation` is sampled over up to 2 s (`shouldMerge` is not called). Custom `Animatable` views do not interpolate `animatableData` per frame outside `KeyframeAnimator`. `.contentTransition` supports cross-fade and vertical numeric roll without per-glyph morphing.
- Semantic colors resolve for the current appearance and multiply their alpha by the chained `Color.opacity` amounts.
- UIKit bridging runs in the native Swift guest. Import the bridge types from `SwiftUI`. Representables keep the coordinator and object for the view's identity, update them on evaluation, and dismantle them when that identity is discarded or the guest shuts down. A UIKit view occupies a transparent frame. Each axis uses the first finite, nonnegative dimension from `sizeThatFits(.unspecified)`, the controller's nonzero preferred size, the view's intrinsic size, or its frame. The final fallback is zero. The host lays out the frame using the existing view tree protocol. Live layout proposals, UIKit drawing, and UIKit view hierarchies require a native UIKit runtime. A hosting controller or hosting configuration used inside a representable emits its SwiftUI content into the same tree. The WASI guest has no UIKit bridge.
- Scenes (protocol section V): the `App` and its scenes are evaluated every pass, so their state re-renders the window. Only the first scene with a window is shown (an iPhone has one); window-only modifiers build and do nothing. The launch runs `willFinishLaunching`/`didFinishLaunching` and the first body pass while inactive, then becomes active (posting `didBecomeActive`, and `onChange(of: scenePhase)` sees `inactive -> active`; on the web build at the first render); every `onOpenURL` runs, outer view before inner (the order iOS uses is not verified); shutdown calls `applicationWillTerminate` unless backgrounded. Scene-era delegate callbacks (`applicationDidBecomeActive`, `application(_:open:options:)`, ...) never run, as in any SwiftUI app on iOS; there is no `UISceneDelegate` / `configurationForConnecting`. `Scene.backgroundTask` requires an OS background-task service. `UIKit` types, `onOpenURL` and the delegate adaptor are not on the web build (no Foundation).
- Structural identity is positional (`if`/`else` branches use distinct `/T` and `/F` paths; state is distinguished by path and view type).
- Whole-root re-evaluation on every state change.
- `Text` takes `String` (no `LocalizedStringKey`); `foregroundColor(nil)` maps to primary.
- Accessibility (protocol section U): `.accessibility*` modifiers merge outermost-last. The spoken label replaces the inspection label. The spoken value replaces the inspection value and leaves the control's editable text alone. A modifier after opacity, clip, background, overlay, or mask attaches to the inspectable content. Other semantics are an `accessibility` object on the inspection node (omitted when those are the only ones). `resolve_label` skips hidden and suppressed nodes, then matches an accessibility label or identifier, and uses an activation point when one is set. A finger tap does not run the default accessibility action. Sort priority reorders inspection children only. `LocalizedStringKey` is the key text, including interpolations, with no bundle lookup. There is no VoiceOver UI: rotors, zoom, direct touch, drag and drop points, invert colors, large content, charts, linked groups and the `responds` flag are stored semantics. `AccessibilityFocusState` technologies are stored and not filtered. Modifiers return `some View`, not `ModifiedContent<_, AccessibilityAttachmentModifier>`. `AccessibilityRotorContent.body` supplies rotor entries. A builder block concatenates every entry and has no `ForEach`. `prepare` is not called. Child and representation elements are the texts of those views.
- `-swift-version 5` language mode is used for the module and apps. macOS/Darwin only for now (autorelease pool, Foundation).
- `-parse-as-library` is passed only when sources contain `@main`; `@main` must start its line.

### Accessibility

| API | Supported entry points |
| --- | --- |
| Modifiers | `.accessibility` through `.accessibilityZoomAction`, including `isEnabled` (false emits nothing). Each returns `some View` |
| Focus | `@AccessibilityFocusState` for `Bool` and optional values, and `for: AccessibilityTechnologies` (stored, not applied) |
| Rotors | `AccessibilityRotorContent.body`, concrete `AccessibilityRotorEntry` (id formatted as a string), `AccessibilityRotorContentBuilder` (any number of entries, no `ForEach`) |
| Chart | `AXChartDescriptorRepresentable.makeChartDescriptor()` title and summary. `updateChartDescriptor` is a no-op |

### Gradients, Canvas and visual effects

| API | Supported entry points |
| --- | --- |
| Gradient views and styles | `LinearGradient(gradient:/colors:/stops:, startPoint:endPoint:)`, `RadialGradient(gradient:/colors:/stops:, center:startRadius:endRadius:)`, `EllipticalGradient(gradient:/colors:/stops:, center:startRadiusFraction:endRadiusFraction:)`, `AngularGradient(gradient:/colors:/stops:, center:startAngle:endAngle:)` and `AngularGradient(gradient:/colors:/stops:, center:angle:)` |
| Gradient data and erasure | `Gradient(colors:)`, `Gradient(stops:)`, `Gradient.Stop(color:location:)`, `Gradient.colorSpace(_:)`, `AnyGradient(_:)`, `AnyShapeStyle(_:)`, `MeshGradient(width:height:locations:colors:background:smoothsColors:colorSpace:)` and its point, Bézier and resolved-color overloads |
| Canvas | `Canvas(opaque:colorMode:rendersAsynchronously:renderer:)` and `Canvas(opaque:colorMode:rendersAsynchronously:renderer:symbols:)` |
| GraphicsContext | `fill(_:with:style:)`, `stroke(_:with:style:)`, `stroke(_:with:lineWidth:)`, `resolve(_:)`, `resolveSymbol(id:)`, `draw(_:at:anchor:)`, `draw(_:in:)`, `drawLayer(content:)`, `clip(to:style:options:)`, `clipToLayer(opacity:options:content:)`, `addFilter(_:options:)` |
| View effects | `blur(radius:opaque:)`, `blendMode(_:)`, `mask(alignment:_:)`, `mask(_:)`, `rotationEffect(_:anchor:)`, `scaleEffect(_:anchor:)`, `scaleEffect(x:y:anchor:)`, `transformEffect(_:)`, `projectionEffect(_:)`, `visualEffect(_:)`, `compositingGroup()`, `drawingGroup(opaque:colorMode:)` |

- Use linear, radial, angular and elliptical gradients as views, shape fills or
  strokes, and foreground or background paints. The gradient, color and stop
  initializers and the corresponding shape-style factories share the same paint.
  Mesh gradients accept point grids or Bézier controls and resolved or environment
  colors. Apple color-space interpolation and folded mesh patches are approximate.
- `AnyShapeStyle` erases supported styles. `.foreground`, `.background` and `.tint`
  inherit their paint. The two- and three-style foreground modifiers supply
  explicit secondary and tertiary styles. System fill levels and selection colors are approximate.
  Gradient symbol palettes, per-run gradient text, safe-area extension for style
  backgrounds and full tint inheritance for controls are gaps.
- `Canvas` draws paths, strokes, text, images and tagged symbols using the
  host-reported size. Context copies share their drawing destination and keep their
  clips, transforms, opacity, filters and blend mode independently. Supported
  filters include blur, projection, hue, saturation, brightness, contrast,
  inversion, grayscale, color multiply, luminance to alpha and alpha threshold.
  The guest runs the renderer synchronously. Resolved metrics, tiled images,
  shaders, shadow and matrix filters, linear filter options, blur dithering and
  Core Graphics access are gaps. Clip-layer bounds use the recorded drawing
  geometry. Text, filters and inverse clips can make those bounds conservative.
- View effects include affine transforms, projection, blur, blend mode, alpha
  masking, clipping, color filters, and compositing and drawing groups.
  `visualEffect` reads local size and the global frame after layout. Effects use
  raster layers in device color space. Hit testing stays in layout coordinates,
  and transformed content can be clipped by the viewport before transformation.
  Linear and extended-linear group backing, transform animation and native
  scroll coordinate spaces are gaps.
