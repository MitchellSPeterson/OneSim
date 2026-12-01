import SwiftUI

// Guest-side behaviour of the control and text styling APIs (issue #146), driven by control_styling_test.py.

struct BadgeLabelStyle: LabelStyle {
    func makeBody(configuration: Configuration) -> some View {
        HStack {
            configuration.title
            Text("badge")
            TitleOnlyLabelStyle().makeBody(configuration: configuration)
        }
    }
}

struct StylingProbe: View {
    @Environment(\.colorScheme) var scheme
    @Environment(\.controlSize) var size
    @Environment(\.menuIndicatorVisibility) var indicator
    @Environment(\.labelsVisibility) var labels
    @Environment(\.redactionReasons) var reasons
    @Environment(\.symbolVariants) var variants
    let name: String
    var body: some View {
        Text("\(name):\(scheme):\(size):\(indicator):\(labels):\(reasons.rawValue):\(variants.contains(.circle)):\(variants.contains(.fill))")
    }
}

struct ControlStylingLab: View {
    @State private var count = 0
    @State private var dark = false
    @State private var light = false
    var body: some View {
        VStack {
          Group {
            Button("Bump") { count += 1 }
            Text("Count \(count)")
                .sensoryFeedback(.success, trigger: count)
                .sensoryFeedback(.impact(weight: .heavy, intensity: 0.5), trigger: count) { old, new in new % 2 == 0 }
                .sensoryFeedback(trigger: count) { old, new in new == 3 ? .impact(flexibility: .soft) : nil }
                .sensoryFeedback(trigger: count) { count == 1 ? .selection : nil }
            Text("Help target").help("Shows help")
            Text("Copy me").textSelection(.enabled)
            Text("Fixed text").textSelection(.disabled)
            Button("Prefer dark") { dark.toggle() }
            Button("Prefer light") { light.toggle() }
            StylingProbe(name: "scheme")
                .preferredColorScheme(dark ? .dark : nil)
                .preferredColorScheme(light ? .light : nil)
          }
          Group {
            Label("Custom", systemImage: "star").labelStyle(BadgeLabelStyle())
            Label("Icon", systemImage: "star").labelStyle(.iconOnly)
            StylingProbe(name: "env")
                .controlSize(.large).menuIndicator(.hidden).labelsVisibility(.hidden)
                .redacted(reason: .privacy).symbolVariant(.circle).symbolVariant(.fill)
            StylingProbe(name: "override")
                .environment(\.controlSize, .mini).environment(\.symbolVariants, .none)
            Toggle("Hidden label", isOn: .constant(true)).labelsVisibility(.hidden)
            Toggle("Shown label", isOn: .constant(true)).labelsHidden().labelsVisibility(.visible)
            VStack {
                Text("Redacted")
                Text("Kept").unredacted()
                Text("Secret").privacySensitive()
            }
            .redacted(reason: .placeholder)
            VStack {
                Text("Private").privacySensitive()
                Text("Public")
            }
            .redacted(reason: .privacy)
          }
          Group {
            Image(systemName: "mic").symbolEffect(.scale.up, options: .repeating.speed(2), isActive: true)
            Image(systemName: "wifi").symbolEffect(.variableColor.iterative.dimInactiveLayers, options: .repeat(.periodic(2, delay: 1)), isActive: false)
            Image(systemName: "bell").symbolEffect(.bounce.down.byLayer, value: count)
            Button("Rounded") {}.buttonBorderShape(.roundedRectangle(radius: 6)).controlSize(.small)
          }
        }
    }
}

@main
struct ControlStylingLabApp: App {
    var body: some Scene { WindowGroup { ControlStylingLab() } }
}
