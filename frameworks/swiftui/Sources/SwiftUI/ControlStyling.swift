#if os(WASI)
import WASILibc
#else
import Foundation
#endif

// Control, label and text styling (issue #146): label styles, control size, button border shapes, help, text
// selection, menu indicators, label visibility, preferred color scheme, redaction, sensory feedback and symbol effects.
// Built-in styles and the resolved environment travel as node modifiers (docs/protocol.md "Control styling");
// custom label styles are evaluated here, like the other control styles in Styles.swift.

// MARK: - Label styles

public struct LabelStyleConfiguration {
    public typealias Title = _StyleLabel
    public typealias Icon = _StyleLabel
    public let title: Title
    public let icon: Icon
}

public protocol LabelStyle {
    associatedtype Body: View
    typealias Configuration = LabelStyleConfiguration
    @ViewBuilder func makeBody(configuration: Configuration) -> Body
    var _labelStyleName: String? { get }
}
extension LabelStyle { public var _labelStyleName: String? { nil } }

/// A built-in style's body: the label node with the style named, so `makeBody` of a built-in style works inside a
/// custom style as it does on iOS.
public struct _BuiltinLabelBody: View, _Primitive {
    public typealias Body = Never
    public var body: Never { fatalError() }
    let configuration: LabelStyleConfiguration
    let name: String
    func _emit(_ path: String) -> Node {
        ["kind": "label", "id": path, "title": _eval(configuration.title, path + "/t"), "icon": _eval(configuration.icon, path + "/i"),
         "modifiers": [["labelStyle": name] as Node]]
    }
}

public struct DefaultLabelStyle: LabelStyle {
    public init() {}
    public var _labelStyleName: String? { "automatic" }
    public func makeBody(configuration: Configuration) -> _BuiltinLabelBody { _BuiltinLabelBody(configuration: configuration, name: "automatic") }
}
public struct IconOnlyLabelStyle: LabelStyle {
    public init() {}
    public var _labelStyleName: String? { "iconOnly" }
    public func makeBody(configuration: Configuration) -> _BuiltinLabelBody { _BuiltinLabelBody(configuration: configuration, name: "iconOnly") }
}
public struct TitleOnlyLabelStyle: LabelStyle {
    public init() {}
    public var _labelStyleName: String? { "titleOnly" }
    public func makeBody(configuration: Configuration) -> _BuiltinLabelBody { _BuiltinLabelBody(configuration: configuration, name: "titleOnly") }
}
public struct TitleAndIconLabelStyle: LabelStyle {
    public init() {}
    public var _labelStyleName: String? { "titleAndIcon" }
    public func makeBody(configuration: Configuration) -> _BuiltinLabelBody { _BuiltinLabelBody(configuration: configuration, name: "titleAndIcon") }
}
extension LabelStyle where Self == DefaultLabelStyle { public static var automatic: DefaultLabelStyle { .init() } }
extension LabelStyle where Self == IconOnlyLabelStyle { public static var iconOnly: IconOnlyLabelStyle { .init() } }
extension LabelStyle where Self == TitleOnlyLabelStyle { public static var titleOnly: TitleOnlyLabelStyle { .init() } }
extension LabelStyle where Self == TitleAndIconLabelStyle { public static var titleAndIcon: TitleAndIconLabelStyle { .init() } }

extension Label where Title == LabelStyleConfiguration.Title, Icon == LabelStyleConfiguration.Icon {
    /// A label from a style configuration, drawn in the style outside the current one.
    public init(_ configuration: LabelStyleConfiguration) { self.init(title: { configuration.title }, icon: { configuration.icon }) }
}

extension View {
    /// A built-in style is a modifier the host applies to the labels below; a custom style's `makeBody` replaces them.
    public func labelStyle<S: LabelStyle>(_ style: S) -> some View {
        let name = style._labelStyleName
        return _CtxView(content: _modified { ["labelStyle": name ?? "automatic"] }) { rt in
            rt.styles.label = name == nil ? { cfg, p in _eval(style.makeBody(configuration: cfg), p) } : nil
        }
    }
}

/// Builds a label at `path` with the custom label style in effect, or nil when none is.
func _customLabel<T: View, I: View>(_ title: T, _ icon: I, _ path: String) -> Node? {
    guard let style = _Runtime.shared.styles.label else { return nil }
    let cfg = LabelStyleConfiguration(title: _styleLabel(title), icon: _styleLabel(icon))
    return _without({ $0.label = nil }) { style(cfg, path) }
}

// MARK: - Control size

public enum ControlSize: CaseIterable, Hashable, Sendable {
    case mini, small, regular, large, extraLarge
    var _wire: String {
        switch self {
        case .mini: return "mini"
        case .small: return "small"
        case .regular: return "regular"
        case .large: return "large"
        case .extraLarge: return "extraLarge"
        }
    }
}

struct _ControlSizeKey: EnvironmentKey { static let defaultValue: ControlSize = .regular }

extension EnvironmentValues {
    public var controlSize: ControlSize { get { self[_ControlSizeKey.self] } set { self[_ControlSizeKey.self] = newValue } }
    public var menuIndicatorVisibility: Visibility { get { self[_MenuIndicatorKey.self] } set { self[_MenuIndicatorKey.self] = newValue } }
    public var labelsVisibility: Visibility { get { self[_LabelsVisibilityKey.self] } set { self[_LabelsVisibilityKey.self] = newValue } }
}

extension View {
    public func controlSize(_ controlSize: ControlSize) -> some View {
        _modified { ["controlSize": controlSize._wire] }._settingEnvironment(\.controlSize, controlSize)
    }
}

// MARK: - Button border shape

/// The shape of a bordered button. Draws as the shape it names (automatic is a capsule on iOS).
public struct ButtonBorderShape: Shape, InsettableShape, Equatable, Sendable {
    enum Kind: Equatable, Sendable { case automatic, capsule, roundedRectangle(CGFloat?), circle }
    let kind: Kind
    var insetAmount: CGFloat = 0
    init(_ kind: Kind, insetAmount: CGFloat = 0) { self.kind = kind; self.insetAmount = insetAmount }
    public static let automatic = ButtonBorderShape(.automatic)
    public static let capsule = ButtonBorderShape(.capsule)
    public static let roundedRectangle = ButtonBorderShape(.roundedRectangle(nil))
    public static let circle = ButtonBorderShape(.circle)
    public static func roundedRectangle(radius: CGFloat) -> ButtonBorderShape { ButtonBorderShape(.roundedRectangle(radius)) }
    public var layoutDirectionBehavior: LayoutDirectionBehavior { .fixed }
    public func path(in rect: CGRect) -> Path {
        let r = rect.insetBy(dx: insetAmount, dy: insetAmount)
        guard !r.isNull else { return Path() }
        switch kind {
        case .automatic, .capsule: return Path(roundedRect: r, cornerRadius: min(r.width, r.height) / 2, style: .continuous)
        case .roundedRectangle(let radius): return Path(roundedRect: r, cornerRadius: radius ?? 7, style: .continuous)
        case .circle: return Path(ellipseIn: r)
        }
    }
    public func inset(by amount: CGFloat) -> ButtonBorderShape { ButtonBorderShape(kind, insetAmount: insetAmount + amount) }
    var _wire: Node {
        switch kind {
        case .automatic: return ["shape": "automatic"]
        case .capsule: return ["shape": "capsule"]
        case .circle: return ["shape": "circle"]
        case .roundedRectangle(let r):
            var n: Node = ["shape": "roundedRectangle"]
            if let r { n["radius"] = Double(r) }
            return n
        }
    }
}

extension View {
    public func buttonBorderShape(_ shape: ButtonBorderShape) -> some View { _modified { ["buttonBorderShape": shape._wire] } }
}

// MARK: - Help

extension View {
    /// iOS shows no tooltip on iPhone; the text becomes the view's accessibility hint.
    public func help(_ textKey: LocalizedStringKey) -> some View { _axHint(textKey.key, true) }
    public func help(_ text: Text) -> some View { _axHint(_plain(text), true) }
    @_disfavoredOverload public func help<S: StringProtocol>(_ text: S) -> some View { _axHint(String(text), true) }
}

// MARK: - Text selection

public protocol TextSelectability {
    static var allowsSelection: Bool { get }
}
public struct EnabledTextSelectability: TextSelectability {
    public init() {}
    public static var allowsSelection: Bool { true }
}
public struct DisabledTextSelectability: TextSelectability {
    public init() {}
    public static var allowsSelection: Bool { false }
}
extension TextSelectability where Self == EnabledTextSelectability { public static var enabled: EnabledTextSelectability { .init() } }
extension TextSelectability where Self == DisabledTextSelectability { public static var disabled: DisabledTextSelectability { .init() } }

struct _TextSelectableKey: EnvironmentKey { static let defaultValue = false }

/// Texts evaluated below a selectable region, collected for its Copy item.
final class _SelectedText { var text = "" }

/// Records the text of the nodes it evaluates.
struct _TextCollect<Content: View>: View, _Flattenable {
    typealias Body = Never
    var body: Never { fatalError() }
    let content: Content
    let box: _SelectedText
    func _children(_ path: String) -> [Node] {
        let nodes = SwiftUI._children(content, path)
        var parts: [String] = []
        func walk(_ n: Node) {
            if n["kind"] as? String == "text", let t = n["text"] as? String { parts.append(t) }
            for key in ["children", "content", "label", "title", "icon"] {
                if let c = n[key] as? Node { walk(c) }
                if let cs = n[key] as? [Node] { cs.forEach(walk) }
            }
        }
        nodes.forEach(walk)
        box.text = parts.joined(separator: "\n")
        return nodes
    }
}

extension View {
    /// `.enabled`: a long press offers Copy, which puts the text of the whole region on the pasteboard (a
    /// `.disabled` region inside it is copied too). `.disabled` alone changes nothing: text is not selectable by default.
    public func textSelection<S: TextSelectability>(_ selectability: S) -> some View {
        _TextSelectionView(content: self, enabled: S.allowsSelection)
    }
}

struct _TextSelectionView<Content: View>: View, _Flattenable {
    typealias Body = Never
    var body: Never { fatalError() }
    let content: Content
    let enabled: Bool
    func _children(_ path: String) -> [Node] {
        let scoped = scope(content)
        guard enabled else { return SwiftUI._children(scoped, path) }
        let box = _SelectedText()
        let menu = _ContextMenuView<_TextCollect<_EnvView>, EmptyView>(content: _TextCollect(content: scoped, box: box), items: { p in
            SwiftUI._children(Button("Copy") { _setPasteboard([box.text]) }, p)
        }, preview: nil)
        return SwiftUI._children(menu, path)
    }
    typealias _EnvView = _CtxView<Content>
    func scope(_ content: Content) -> _CtxView<Content> {
        _CtxView(content: content) { rt in
            var env = EnvironmentValues()
            env[_TextSelectableKey.self] = enabled
            rt.envObjects = env.values
            rt.envLocal.formUnion(env.setKeys)
        }
    }
}

// MARK: - Menu indicator and label visibility

struct _MenuIndicatorKey: EnvironmentKey { static let defaultValue: Visibility = .automatic }
struct _LabelsVisibilityKey: EnvironmentKey { static let defaultValue: Visibility = .automatic }

extension Visibility {
    var _wire: String {
        switch self {
        case .automatic: return "automatic"
        case .visible: return "visible"
        case .hidden: return "hidden"
        }
    }
}

extension View {
    public func menuIndicator(_ visibility: Visibility) -> some View {
        _modified { ["menuIndicator": visibility._wire] }._settingEnvironment(\.menuIndicatorVisibility, visibility)
    }
    /// Hides (or shows) the labels of the controls below, like `labelsHidden()`.
    public func labelsVisibility(_ visibility: Visibility) -> some View {
        _CtxView(content: self) { rt in
            var env = EnvironmentValues()
            env.labelsVisibility = visibility
            rt.envObjects = env.values
            rt.envLocal.formUnion(env.setKeys)
            if visibility != .automatic { rt.styles.labelsHidden = visibility == .hidden }
        }
    }
}

// MARK: - Preferred color scheme

/// The color scheme the views of one evaluation prefer (the first one met wins) and the one the last evaluation ran
/// with. `\.colorScheme` reads `applied`; the root node carries it to the host, which renders the window in it.
enum _PreferredScheme {
    nonisolated(unsafe) static var now: ColorScheme?
    nonisolated(unsafe) static var applied: ColorScheme?
    nonisolated(unsafe) static var reruns = 0
    /// Called after a pass: true when the preference changed what the pass should have read (re-evaluate once).
    static func settle() -> Bool {
        defer { now = nil }
        guard now != applied else { reruns = 0; return false }
        applied = now
        reruns += 1
        if reruns > 2 { reruns = 0; return false }
        return true
    }
    static var modifier: Node? { applied.map { ["preferredColorScheme": $0 == .dark ? "dark" : "light"] } }
}

struct _PreferredSchemeView<Content: View>: View, _Flattenable {
    typealias Body = Never
    var body: Never { fatalError() }
    let content: Content
    let scheme: ColorScheme?
    func _children(_ path: String) -> [Node] {
        if let scheme, _PreferredScheme.now == nil { _PreferredScheme.now = scheme }
        return SwiftUI._children(content, path)
    }
}

extension View {
    /// Applies to the whole window (iOS applies it to the nearest presentation).
    public func preferredColorScheme(_ colorScheme: ColorScheme?) -> some View { _PreferredSchemeView(content: self, scheme: colorScheme) }
}

// MARK: - Redaction

/// Changes the environment for its content and tags the content's nodes with a modifier computed from the new one.
struct _EnvModView<Content: View>: View, _Flattenable {
    typealias Body = Never
    var body: Never { fatalError() }
    let content: Content
    let apply: (inout EnvironmentValues) -> Node?
    func _children(_ path: String) -> [Node] {
        var env = EnvironmentValues()
        let mod = apply(&env)
        let values = env.values, keys = env.setKeys
        let view = _CtxView(content: content) { rt in rt.envObjects = values; rt.envLocal.formUnion(keys) }
        guard let mod else { return SwiftUI._children(view, path) }
        return _modTargets(view, path).map { var n = $0; n["modifiers"] = ((n["modifiers"] as? [Node]) ?? []) + [mod]; return n }
    }
}

extension RedactionReasons {
    /// What the reasons draw: placeholder bars for `.placeholder`; `.privacy` only redacts privacy-sensitive views.
    var _drawsPlaceholder: Bool { contains(.placeholder) }
}

extension View {
    public func redacted(reason: RedactionReasons) -> some View {
        _EnvModView(content: self) { env in
            env.redactionReasons.formUnion(reason)
            return env.redactionReasons._drawsPlaceholder ? ["redacted": "placeholder"] : nil
        }
    }
    public func unredacted() -> some View {
        _EnvModView(content: self) { env in
            env.redactionReasons = []
            return ["redacted": NSNull()]
        }
    }
    /// Redacted when an ancestor redacts for `.privacy`.
    public func privacySensitive(_ sensitive: Bool = true) -> some View {
        _EnvModView(content: self) { env in
            let reasons = env.redactionReasons
            return sensitive && reasons.contains(.privacy) && !reasons._drawsPlaceholder ? ["redacted": "privacy"] : nil
        }
    }
}

// MARK: - Symbol variants

extension SymbolVariants {
    var _wire: [String] {
        var parts: [String] = []
        if contains(.slash) { parts.append("slash") }
        if contains(.circle) { parts.append("circle") } else if contains(.square) { parts.append("square") } else if contains(.rectangle) { parts.append("rectangle") }
        if contains(.fill) { parts.append("fill") }
        return parts
    }
}

extension View {
    /// Adds the variant to the ones in effect (as on iOS; `.none` adds nothing). Set `\.symbolVariants` to replace them.
    public func symbolVariant(_ variant: SymbolVariants) -> some View {
        _EnvModView(content: self) { env in
            env.symbolVariants = env.symbolVariants.union(variant)
            return ["symbolVariant": env.symbolVariants._wire]
        }
    }
}

// MARK: - Sensory feedback

public struct SensoryFeedback: Equatable, Hashable, Sendable {
    public struct Weight: Equatable, Hashable, Sendable {
        let name: String
        public static let light = Weight(name: "light")
        public static let medium = Weight(name: "medium")
        public static let heavy = Weight(name: "heavy")
    }
    public struct Flexibility: Equatable, Hashable, Sendable {
        let name: String
        public static let rigid = Flexibility(name: "rigid")
        public static let solid = Flexibility(name: "solid")
        public static let soft = Flexibility(name: "soft")
    }
    let name: String
    var weight: Weight?
    var flexibility: Flexibility?
    var intensity: Double?
    init(_ name: String) { self.name = name }
    public static let success = SensoryFeedback("success")
    public static let warning = SensoryFeedback("warning")
    public static let error = SensoryFeedback("error")
    public static let selection = SensoryFeedback("selection")
    public static let increase = SensoryFeedback("increase")
    public static let decrease = SensoryFeedback("decrease")
    public static let start = SensoryFeedback("start")
    public static let stop = SensoryFeedback("stop")
    public static let alignment = SensoryFeedback("alignment")
    public static let levelChange = SensoryFeedback("levelChange")
    public static let pathComplete = SensoryFeedback("pathComplete")
    public static let impact = SensoryFeedback("impact")
    public static func impact(weight: Weight = .medium, intensity: Double = 1.0) -> SensoryFeedback {
        var f = SensoryFeedback("impact"); f.weight = weight; f.intensity = intensity; return f
    }
    public static func impact(flexibility: Flexibility, intensity: Double = 1.0) -> SensoryFeedback {
        var f = SensoryFeedback("impact"); f.flexibility = flexibility; f.intensity = intensity; return f
    }
    var _wire: Node {
        var n: Node = ["type": name]
        if let weight { n["weight"] = weight.name }
        if let flexibility { n["flexibility"] = flexibility.name }
        if let intensity { n["intensity"] = intensity }
        return n
    }
    /// iPhone plays it as a haptic: reported to the host as `module.called` (nothing vibrates).
    func _play() {
        _send(["type": "event", "name": "module.called",
               "detail": ["module": "SensoryFeedback", "method": "perform", "args": [_wire]] as Node])
    }
}

extension View {
    /// Plays `feedback` when `trigger` changes.
    public func sensoryFeedback<T: Equatable>(_ feedback: SensoryFeedback, trigger: T) -> some View {
        _ChangeView(content: self, value: trigger, initial: false) { _, _ in feedback._play() }
    }
    /// Plays `feedback` when `trigger` changes and `condition(old, new)` is true.
    public func sensoryFeedback<T: Equatable>(_ feedback: SensoryFeedback, trigger: T,
                                              condition: @escaping (_ oldValue: T, _ newValue: T) -> Bool) -> some View {
        _ChangeView(content: self, value: trigger, initial: false) { old, new in if condition(old, new) { feedback._play() } }
    }
    /// Plays the feedback `feedback(old, new)` returns, if any, when `trigger` changes.
    public func sensoryFeedback<T: Equatable>(trigger: T, _ feedback: @escaping (_ oldValue: T, _ newValue: T) -> SensoryFeedback?) -> some View {
        _ChangeView(content: self, value: trigger, initial: false) { old, new in feedback(old, new)?._play() }
    }
    /// Plays the feedback `feedback()` returns, if any, when `trigger` changes.
    public func sensoryFeedback<T: Equatable>(trigger: T, _ feedback: @escaping () -> SensoryFeedback?) -> some View {
        _ChangeView(content: self, value: trigger, initial: false) { _, _ in feedback()?._play() }
    }
}

// MARK: - Symbol effects (the Symbols framework)

public protocol SymbolEffect: Hashable, Sendable {
    var _effect: _SymbolEffectSpec { get }
}
public protocol IndefiniteSymbolEffect {}
public protocol DiscreteSymbolEffect {}
public protocol TransitionSymbolEffect {}
public protocol ContentTransitionSymbolEffect {}

/// Wire form of an effect: its name, variant and scope.
public struct _SymbolEffectSpec: Hashable, Sendable {
    var effect: String
    var direction: String?
    var scope: String?
}

/// Effect variants shared by the effect types: direction (`up`, `down`, ...) and layer scope.
public protocol _SymbolEffectBuilder: SymbolEffect {
    init(_spec: _SymbolEffectSpec)
}
extension _SymbolEffectBuilder {
    func _with(direction: String? = nil, scope: String? = nil) -> Self {
        var s = _effect
        if let direction { s.direction = direction }
        if let scope { s.scope = scope }
        return Self(_spec: s)
    }
    public var byLayer: Self { _with(scope: "byLayer") }
    public var wholeSymbol: Self { _with(scope: "wholeSymbol") }
}

public struct BounceSymbolEffect: _SymbolEffectBuilder, DiscreteSymbolEffect, IndefiniteSymbolEffect {
    public let _effect: _SymbolEffectSpec
    public init(_spec: _SymbolEffectSpec) { _effect = _spec }
    public var up: Self { _with(direction: "up") }
    public var down: Self { _with(direction: "down") }
}
public struct PulseSymbolEffect: _SymbolEffectBuilder, DiscreteSymbolEffect, IndefiniteSymbolEffect {
    public let _effect: _SymbolEffectSpec
    public init(_spec: _SymbolEffectSpec) { _effect = _spec }
}
public struct VariableColorSymbolEffect: _SymbolEffectBuilder, DiscreteSymbolEffect, IndefiniteSymbolEffect {
    public let _effect: _SymbolEffectSpec
    public init(_spec: _SymbolEffectSpec) { _effect = _spec }
    public var iterative: Self { _with(direction: "iterative") }
    public var cumulative: Self { _with(direction: "cumulative") }
    public var reversing: Self { _with(direction: "reversing") }
    public var nonReversing: Self { _with(direction: "nonReversing") }
    public var hideInactiveLayers: Self { _with(scope: "hideInactiveLayers") }
    public var dimInactiveLayers: Self { _with(scope: "dimInactiveLayers") }
}
public struct ScaleSymbolEffect: _SymbolEffectBuilder, IndefiniteSymbolEffect {
    public let _effect: _SymbolEffectSpec
    public init(_spec: _SymbolEffectSpec) { _effect = _spec }
    public var up: Self { _with(direction: "up") }
    public var down: Self { _with(direction: "down") }
}
public struct AppearSymbolEffect: _SymbolEffectBuilder, IndefiniteSymbolEffect, TransitionSymbolEffect {
    public let _effect: _SymbolEffectSpec
    public init(_spec: _SymbolEffectSpec) { _effect = _spec }
    public var up: Self { _with(direction: "up") }
    public var down: Self { _with(direction: "down") }
}
public struct DisappearSymbolEffect: _SymbolEffectBuilder, IndefiniteSymbolEffect, TransitionSymbolEffect {
    public let _effect: _SymbolEffectSpec
    public init(_spec: _SymbolEffectSpec) { _effect = _spec }
    public var up: Self { _with(direction: "up") }
    public var down: Self { _with(direction: "down") }
}
public struct ReplaceSymbolEffect: _SymbolEffectBuilder, ContentTransitionSymbolEffect {
    public let _effect: _SymbolEffectSpec
    public init(_spec: _SymbolEffectSpec) { _effect = _spec }
    public var downUp: Self { _with(direction: "downUp") }
    public var upUp: Self { _with(direction: "upUp") }
    public var offUp: Self { _with(direction: "offUp") }
}
public struct WiggleSymbolEffect: _SymbolEffectBuilder, DiscreteSymbolEffect, IndefiniteSymbolEffect {
    public let _effect: _SymbolEffectSpec
    public init(_spec: _SymbolEffectSpec) { _effect = _spec }
    public var up: Self { _with(direction: "up") }
    public var down: Self { _with(direction: "down") }
    public var left: Self { _with(direction: "left") }
    public var right: Self { _with(direction: "right") }
    public var forward: Self { _with(direction: "forward") }
    public var backward: Self { _with(direction: "backward") }
    public var clockwise: Self { _with(direction: "clockwise") }
    public var counterClockwise: Self { _with(direction: "counterClockwise") }
    public func custom(angle: Angle) -> Self { _with(direction: "angle:\(angle.degrees)") }
}
public struct RotateSymbolEffect: _SymbolEffectBuilder, DiscreteSymbolEffect, IndefiniteSymbolEffect {
    public let _effect: _SymbolEffectSpec
    public init(_spec: _SymbolEffectSpec) { _effect = _spec }
    public var clockwise: Self { _with(direction: "clockwise") }
    public var counterClockwise: Self { _with(direction: "counterClockwise") }
}
public struct BreatheSymbolEffect: _SymbolEffectBuilder, DiscreteSymbolEffect, IndefiniteSymbolEffect {
    public let _effect: _SymbolEffectSpec
    public init(_spec: _SymbolEffectSpec) { _effect = _spec }
    public var pulse: Self { _with(direction: "pulse") }
    public var plain: Self { _with(direction: "plain") }
}
public struct DrawOnSymbolEffect: _SymbolEffectBuilder, IndefiniteSymbolEffect, TransitionSymbolEffect {
    public let _effect: _SymbolEffectSpec
    public init(_spec: _SymbolEffectSpec) { _effect = _spec }
    public var individually: Self { _with(scope: "individually") }
}
public struct DrawOffSymbolEffect: _SymbolEffectBuilder, IndefiniteSymbolEffect, TransitionSymbolEffect {
    public let _effect: _SymbolEffectSpec
    public init(_spec: _SymbolEffectSpec) { _effect = _spec }
    public var individually: Self { _with(scope: "individually") }
    public var reversed: Self { _with(direction: "reversed") }
    public var nonReversed: Self { _with(direction: "nonReversed") }
}

extension SymbolEffect where Self == BounceSymbolEffect { public static var bounce: BounceSymbolEffect { .init(_spec: .init(effect: "bounce")) } }
extension SymbolEffect where Self == PulseSymbolEffect { public static var pulse: PulseSymbolEffect { .init(_spec: .init(effect: "pulse")) } }
extension SymbolEffect where Self == VariableColorSymbolEffect { public static var variableColor: VariableColorSymbolEffect { .init(_spec: .init(effect: "variableColor")) } }
extension SymbolEffect where Self == ScaleSymbolEffect { public static var scale: ScaleSymbolEffect { .init(_spec: .init(effect: "scale")) } }
extension SymbolEffect where Self == AppearSymbolEffect { public static var appear: AppearSymbolEffect { .init(_spec: .init(effect: "appear")) } }
extension SymbolEffect where Self == DisappearSymbolEffect { public static var disappear: DisappearSymbolEffect { .init(_spec: .init(effect: "disappear")) } }
extension SymbolEffect where Self == ReplaceSymbolEffect { public static var replace: ReplaceSymbolEffect { .init(_spec: .init(effect: "replace")) } }
extension SymbolEffect where Self == WiggleSymbolEffect { public static var wiggle: WiggleSymbolEffect { .init(_spec: .init(effect: "wiggle")) } }
extension SymbolEffect where Self == RotateSymbolEffect { public static var rotate: RotateSymbolEffect { .init(_spec: .init(effect: "rotate")) } }
extension SymbolEffect where Self == BreatheSymbolEffect { public static var breathe: BreatheSymbolEffect { .init(_spec: .init(effect: "breathe")) } }
extension SymbolEffect where Self == DrawOnSymbolEffect { public static var drawOn: DrawOnSymbolEffect { .init(_spec: .init(effect: "drawOn")) } }
extension SymbolEffect where Self == DrawOffSymbolEffect { public static var drawOff: DrawOffSymbolEffect { .init(_spec: .init(effect: "drawOff")) } }

/// Repeat count and speed of a symbol effect. Accepted; OneSim draws effects at rest.
public struct SymbolEffectOptions: Equatable, Hashable, Sendable {
    public struct RepeatBehavior: Equatable, Hashable, Sendable {
        let count: Int?
        let delay: Double?
        public static var continuous: RepeatBehavior { RepeatBehavior(count: nil, delay: nil) }
        public static func periodic(_ count: Int? = nil, delay: Double? = nil) -> RepeatBehavior { RepeatBehavior(count: count, delay: delay) }
        public static func periodic(delay: Double? = nil) -> RepeatBehavior { RepeatBehavior(count: nil, delay: delay) }
    }
    var repeatBehavior: RepeatBehavior?
    var speedValue = 1.0
    var repeats = false
    public static var `default`: SymbolEffectOptions { .init() }
    public static var repeating: SymbolEffectOptions { SymbolEffectOptions().repeating }
    public static var nonRepeating: SymbolEffectOptions { SymbolEffectOptions().nonRepeating }
    public static func `repeat`(_ count: Int?) -> SymbolEffectOptions { SymbolEffectOptions().repeat(count) }
    public static func `repeat`(_ behavior: RepeatBehavior) -> SymbolEffectOptions { SymbolEffectOptions().repeat(behavior) }
    public static func speed(_ speed: Double) -> SymbolEffectOptions { SymbolEffectOptions().speed(speed) }
    public var repeating: SymbolEffectOptions { var o = self; o.repeats = true; return o }
    public var nonRepeating: SymbolEffectOptions { var o = self; o.repeats = false; o.repeatBehavior = nil; return o }
    public func `repeat`(_ count: Int?) -> SymbolEffectOptions { var o = self; o.repeats = count != 1; o.repeatBehavior = .periodic(count); return o }
    public func `repeat`(_ behavior: RepeatBehavior) -> SymbolEffectOptions { var o = self; o.repeats = true; o.repeatBehavior = behavior; return o }
    public func speed(_ speed: Double) -> SymbolEffectOptions { var o = self; o.speedValue = speed; return o }
}

extension View {
    /// An indefinite effect while `isActive`. Animated effects draw at rest; `.scale` and `.disappear` hold their
    /// active state.
    public func symbolEffect<T: IndefiniteSymbolEffect & SymbolEffect>(_ effect: T, options: SymbolEffectOptions = .default,
                                                                      isActive: Bool = true) -> some View {
        _modified { _symbolEffectWire(effect._effect, active: isActive) }
    }
    /// A discrete effect played when `value` changes; the symbol draws at rest.
    public func symbolEffect<T: DiscreteSymbolEffect & SymbolEffect, U: Equatable>(_ effect: T, options: SymbolEffectOptions = .default,
                                                                                   value: U) -> some View {
        _modified { _symbolEffectWire(effect._effect, active: false) }
    }
}

func _symbolEffectWire(_ spec: _SymbolEffectSpec, active: Bool) -> Node {
    var e: Node = ["effect": spec.effect, "active": active]
    if let d = spec.direction { e["direction"] = d }
    return ["symbolEffect": e]
}
