import Foundation

public enum ColorSchemeContrast: Hashable { case standard, increased }
public enum LegibilityWeight: Hashable { case regular, bold }
public enum ContentSizeCategory: CaseIterable, Hashable, Comparable {
    case extraSmall, small, medium, large, extraLarge, extraExtraLarge, extraExtraExtraLarge
    case accessibilityMedium, accessibilityLarge, accessibilityExtraLarge, accessibilityExtraExtraLarge, accessibilityExtraExtraExtraLarge
    public var isAccessibilityCategory: Bool { self >= .accessibilityMedium }
    public static func < (lhs: Self, rhs: Self) -> Bool { allCases.firstIndex(of: lhs)! < allCases.firstIndex(of: rhs)! }
}

public struct RedactionReasons: OptionSet, Sendable {
    public let rawValue: Int
    public init(rawValue: Int) { self.rawValue = rawValue }
    public static let placeholder = Self(rawValue: 1)
    public static let privacy = Self(rawValue: 2)
    public static let invalidated = Self(rawValue: 4)
}

public struct SymbolVariants: Hashable, Sendable {
    private let bits: Int
    private init(_ bits: Int) { self.bits = bits }
    public static let none = Self(0), circle = Self(1), square = Self(2), rectangle = Self(4), fill = Self(8), slash = Self(16)
    public var circle: Self { Self(bits | Self.circle.bits) }
    public var square: Self { Self(bits | Self.square.bits) }
    public var rectangle: Self { Self(bits | Self.rectangle.bits) }
    public var fill: Self { Self(bits | Self.fill.bits) }
    public var slash: Self { Self(bits | Self.slash.bits) }
    public func contains(_ other: Self) -> Bool { bits & other.bits == other.bits }
}

public struct PresentationMode {
    let presented: Bool
    let action: () -> Void
    public var isPresented: Bool { presented }
    public mutating func dismiss() { action() }
}

extension Image { public typealias Scale = ImageScale }

extension View {
    public func lineSpacing(_ spacing: CGFloat) -> some View { environment(\.lineSpacing, spacing) }
    public func redacted(reason: RedactionReasons) -> some View {
        _CtxView(content: self) { rt in
            var env = EnvironmentValues()
            env.redactionReasons.formUnion(reason)
            rt.envObjects = env.values
            rt.envLocal.formUnion(env.setKeys)
        }
    }
    public func unredacted() -> some View { _settingEnvironment(\.redactionReasons, []) }
    public func symbolVariant(_ variant: SymbolVariants) -> some View { _settingEnvironment(\.symbolVariants, variant) }
}

private struct _FontKey: EnvironmentKey { static let defaultValue: Font? = nil }
private struct _LineLimitKey: EnvironmentKey { static let defaultValue: Int? = nil }
private struct _AlignmentKey: EnvironmentKey { static let defaultValue: TextAlignment = .leading }
private struct _TruncationKey: EnvironmentKey { static let defaultValue: Text.TruncationMode = .tail }
private struct _TextCaseKey: EnvironmentKey { static let defaultValue: Text.Case? = nil }
private struct _MinimumScaleKey: EnvironmentKey { static let defaultValue: CGFloat = 1 }
private struct _LineSpacingKey: EnvironmentKey { static let defaultValue: CGFloat = 0 }
private struct _DirectionKey: EnvironmentKey { static let defaultValue: LayoutDirection = .leftToRight }
private struct _DisplayScaleKey: EnvironmentKey { static var defaultValue: CGFloat { _Runtime.shared.displayScale } }
private struct _PixelLengthKey: EnvironmentKey { static let defaultValue: CGFloat? = nil }
private struct _ContrastKey: EnvironmentKey { static let defaultValue: ColorSchemeContrast = .standard }
private struct _ImageScaleKey: EnvironmentKey { static let defaultValue: ImageScale = .medium }
private struct _LuminanceKey: EnvironmentKey { static let defaultValue = false }
private struct _ReduceMotionKey: EnvironmentKey { static let defaultValue = false }
private struct _VoiceOverKey: EnvironmentKey { static let defaultValue = false }
private struct _ReduceTransparencyKey: EnvironmentKey { static let defaultValue = false }
private struct _DifferentiateKey: EnvironmentKey { static let defaultValue = false }
private struct _InvertColorsKey: EnvironmentKey { static let defaultValue = false }
private struct _ButtonShapesKey: EnvironmentKey { static let defaultValue = false }
private struct _LegibilityKey: EnvironmentKey { static let defaultValue: LegibilityWeight? = nil }
private struct _PresentedKey: EnvironmentKey {
    static var defaultValue: Bool { _Runtime.shared.dismissHook != nil || (_Runtime.shared.nav?.collectingDepth ?? 0) > 0 }
}
private struct _FocusedKey: EnvironmentKey { static var defaultValue: Bool { _Runtime.shared.swiftInput.scopedFocus || _Runtime.shared.textInput.focus.contains { $0.isFocused() } } }
private struct _PresentationModeKey: EnvironmentKey { static let defaultValue: Binding<PresentationMode>? = nil }
private struct _RedactionKey: EnvironmentKey { static let defaultValue: RedactionReasons = [] }
private struct _BackgroundStyleKey: EnvironmentKey { static let defaultValue: AnyShapeStyle? = nil }
private struct _SymbolVariantsKey: EnvironmentKey { static let defaultValue: SymbolVariants = .none }

extension EnvironmentValues {
    public var font: Font? { get { self[_FontKey.self] } set { self[_FontKey.self] = newValue } }
    public var lineLimit: Int? { get { self[_LineLimitKey.self] } set { self[_LineLimitKey.self] = newValue } }
    public var multilineTextAlignment: TextAlignment { get { self[_AlignmentKey.self] } set { self[_AlignmentKey.self] = newValue } }
    public var truncationMode: Text.TruncationMode { get { self[_TruncationKey.self] } set { self[_TruncationKey.self] = newValue } }
    public var textCase: Text.Case? { get { self[_TextCaseKey.self] } set { self[_TextCaseKey.self] = newValue } }
    public var minimumScaleFactor: CGFloat { get { self[_MinimumScaleKey.self] } set { self[_MinimumScaleKey.self] = newValue } }
    public var lineSpacing: CGFloat { get { self[_LineSpacingKey.self] } set { self[_LineSpacingKey.self] = newValue } }
    public var layoutDirection: LayoutDirection { get { self[_DirectionKey.self] } set { self[_DirectionKey.self] = newValue } }
    public var displayScale: CGFloat { get { self[_DisplayScaleKey.self] } set { self[_DisplayScaleKey.self] = newValue } }
    public var pixelLength: CGFloat {
        get { self[_PixelLengthKey.self] ?? 1 / displayScale }
        set { self[_PixelLengthKey.self] = newValue }
    }
    public var colorSchemeContrast: ColorSchemeContrast { get { self[_ContrastKey.self] } set { self[_ContrastKey.self] = newValue } }
    public var sizeCategory: ContentSizeCategory {
        get { ContentSizeCategory.allCases[DynamicTypeSize.allCases.firstIndex(of: dynamicTypeSize)!] }
        set { dynamicTypeSize = DynamicTypeSize.allCases[ContentSizeCategory.allCases.firstIndex(of: newValue)!] }
    }
    public var imageScale: ImageScale { get { self[_ImageScaleKey.self] } set { self[_ImageScaleKey.self] = newValue } }
    public var isLuminanceReduced: Bool { get { self[_LuminanceKey.self] } set { self[_LuminanceKey.self] = newValue } }
    public var accessibilityReduceMotion: Bool { get { self[_ReduceMotionKey.self] } set { self[_ReduceMotionKey.self] = newValue } }
    public var accessibilityVoiceOverEnabled: Bool { get { self[_VoiceOverKey.self] } set { self[_VoiceOverKey.self] = newValue } }
    public var accessibilityReduceTransparency: Bool { get { self[_ReduceTransparencyKey.self] } set { self[_ReduceTransparencyKey.self] = newValue } }
    public var accessibilityDifferentiateWithoutColor: Bool { get { self[_DifferentiateKey.self] } set { self[_DifferentiateKey.self] = newValue } }
    public var accessibilityInvertColors: Bool { get { self[_InvertColorsKey.self] } set { self[_InvertColorsKey.self] = newValue } }
    public var accessibilityShowButtonShapes: Bool { get { self[_ButtonShapesKey.self] } set { self[_ButtonShapesKey.self] = newValue } }
    public var legibilityWeight: LegibilityWeight? { get { self[_LegibilityKey.self] } set { self[_LegibilityKey.self] = newValue } }
    public var isPresented: Bool { get { self[_PresentedKey.self] } set { self[_PresentedKey.self] = newValue } }
    public var isFocused: Bool { get { self[_FocusedKey.self] } set { self[_FocusedKey.self] = newValue } }
    public var redactionReasons: RedactionReasons { get { self[_RedactionKey.self] } set { self[_RedactionKey.self] = newValue } }
    public var backgroundStyle: AnyShapeStyle? { get { self[_BackgroundStyleKey.self] } set { self[_BackgroundStyleKey.self] = newValue } }
    public var symbolVariants: SymbolVariants { get { self[_SymbolVariantsKey.self] } set { self[_SymbolVariantsKey.self] = newValue } }
    public var presentationMode: Binding<PresentationMode> {
        get {
            if let override = self[_PresentationModeKey.self] { return override }
            let mode = PresentationMode(presented: isPresented, action: dismiss.action)
            return Binding(get: { mode }, set: { _ in })
        }
        set { self[_PresentationModeKey.self] = newValue }
    }
}
