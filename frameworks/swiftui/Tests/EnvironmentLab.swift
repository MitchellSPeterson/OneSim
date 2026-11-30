import SwiftUI

struct EnvironmentProbe: View {
    let name: String
    @Environment(\.font) var font
    @Environment(\.colorSchemeContrast) var contrast
    @Environment(\.isLuminanceReduced) var luminance
    @Environment(\.accessibilityReduceTransparency) var transparency
    @Environment(\.accessibilityDifferentiateWithoutColor) var differentiate
    @Environment(\.accessibilityInvertColors) var invert
    @Environment(\.accessibilityShowButtonShapes) var buttonShapes
    @Environment(\.legibilityWeight) var legibility
    @Environment(\.backgroundStyle) var backgroundStyle
    @Environment(\.lineLimit) var limit
    @Environment(\.multilineTextAlignment) var alignment
    @Environment(\.truncationMode) var truncation
    @Environment(\.textCase) var textCase
    @Environment(\.minimumScaleFactor) var scale
    @Environment(\.lineSpacing) var spacing
    @Environment(\.layoutDirection) var direction
    @Environment(\.displayScale) var displayScale
    @Environment(\.pixelLength) var pixelLength
    @Environment(\.dynamicTypeSize) var dynamicType
    @Environment(\.sizeCategory) var category
    @Environment(\.imageScale) var imageScale
    @Environment(\.accessibilityReduceMotion) var reduceMotion
    @Environment(\.accessibilityVoiceOverEnabled) var voiceOver
    @Environment(\.redactionReasons) var redaction
    @Environment(\.symbolVariants) var variants
    @Environment(\.isPresented) var presented
    @Environment(\.isFocused) var focused
    var body: some View {
        Text("\(name):\(limit.map(String.init) ?? "nil"):\(alignment):\(truncation):\(textCase.map { "\($0)" } ?? "nil"):\(scale):\(spacing):\(direction):\(displayScale):\(pixelLength):\(dynamicType):\(category):\(imageScale):\(reduceMotion):\(voiceOver):\(redaction.contains(.placeholder)):\(variants.contains(.fill)):\(presented):\(focused):\(font != nil):\(contrast):\(luminance):\(transparency):\(differentiate):\(invert):\(buttonShapes):\(legibility != nil):\(backgroundStyle != nil)")
    }
}

struct EnvironmentLab: View {
    var body: some View {
        VStack {
            EnvironmentProbe(name: "default")
            EnvironmentProbe(name: "outer")
                .font(.headline).lineLimit(2).multilineTextAlignment(.center).truncationMode(.head)
                .textCase(.uppercase).minimumScaleFactor(0.5).lineSpacing(3).imageScale(.large)
                .redacted(reason: .placeholder).symbolVariant(.fill)
                .environment(\.displayScale, 2).environment(\.accessibilityReduceMotion, true)
                .environment(\.accessibilityVoiceOverEnabled, true).environment(\.layoutDirection, .rightToLeft)
                .environment(\.colorSchemeContrast, .increased).environment(\.isLuminanceReduced, true)
                .environment(\.accessibilityReduceTransparency, true).environment(\.accessibilityDifferentiateWithoutColor, true)
                .environment(\.accessibilityInvertColors, true).environment(\.accessibilityShowButtonShapes, true)
                .environment(\.legibilityWeight, .bold).backgroundStyle(Color.red)
            EnvironmentProbe(name: "nested").environment(\.lineLimit, 4).environment(\.lineLimit, 3)
                .environment(\.pixelLength, 0.125)
            EnvironmentProbe(name: "sibling")
        }
    }
}
