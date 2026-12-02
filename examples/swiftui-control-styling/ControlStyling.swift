import SwiftUI

// Control, label and text styling: label styles (built-in and custom), labelsVisibility, symbol variants and
// effects, control sizes, button border shapes, menu indicators, redaction and preferredColorScheme.
// Builds unchanged against Apple's SwiftUI (scripts/build-ios-sim.sh); the reference states are in
// tests/fixtures/ios27/swiftui-control-styling-ios/ (iOS 27.2) and tests/fixtures/swiftui-control-styling-ios/ (iOS 26.5).

@main
struct ControlStylingApp: App {
    var body: some Scene {
        WindowGroup { ControlStylingView() }
    }
}

/// The icon above a caption-sized title.
struct VerticalLabelStyle: LabelStyle {
    func makeBody(configuration: Configuration) -> some View {
        VStack(spacing: 4) {
            configuration.icon
            configuration.title.font(.caption)
        }
    }
}

struct ControlStylingView: View {
    @State private var page = "Labels"
    var body: some View {
        VStack(spacing: 20) {
            HStack(spacing: 16) {
                ForEach(["Labels", "Sizes", "Redact", "Dark"], id: \.self) { name in
                    Button(name) { page = name }
                }
            }
            switch page {
            case "Sizes": SizesPage()
            case "Redact": RedactPage()
            case "Dark": DarkPage()
            default: LabelsPage()
            }
            Spacer()
        }
        .padding(.top, 8)
    }
}

struct LabelsPage: View {
    @State private var wifi = true
    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Group {
                Label("Automatic", systemImage: "star")
                Label("Title and icon", systemImage: "star").labelStyle(.titleAndIcon)
                Label("Icon only", systemImage: "star").labelStyle(.iconOnly)
                Label("Title only", systemImage: "star").labelStyle(.titleOnly)
                Label("Vertical", systemImage: "folder").labelStyle(VerticalLabelStyle())
            }
            HStack(spacing: 12) {
                Label("Inbox", systemImage: "tray")
                Label("Sent", systemImage: "paperplane")
            }
            .labelStyle(.iconOnly)
            Button("Add", systemImage: "plus") {}
                .labelStyle(.iconOnly)
                .buttonStyle(.bordered)
                .help("Adds an item")
            Toggle("Wi-Fi", isOn: $wifi).labelsVisibility(.hidden)
            HStack(spacing: 16) {
                Image(systemName: "heart")
                Image(systemName: "heart").symbolVariant(.fill)
                Image(systemName: "bell").symbolVariant(.slash)
                Image(systemName: "person").symbolVariant(.circle.fill)
                Image(systemName: "star").symbolVariant(.square)
                Image(systemName: "folder").symbolVariant(.none)
            }
            HStack(spacing: 16) {
                Image(systemName: "trash")
                Image(systemName: "pencil")
                Image(systemName: "heart").symbolVariant(.none)
                Image(systemName: "heart").symbolVariant(.circle)
                Label("Fill", systemImage: "bookmark")
            }
            .symbolVariant(.fill)
            HStack(spacing: 16) {
                Image(systemName: "wifi").symbolEffect(.bounce, value: 0)
                Image(systemName: "bell").symbolEffect(.disappear, isActive: true)
                Image(systemName: "bell").symbolEffect(.appear, isActive: false)
                Image(systemName: "mic").symbolEffect(.scale.up, isActive: true)
                Image(systemName: "mic").symbolEffect(.scale.down, isActive: true)
                Text("End")
            }
        }
        .padding(.horizontal, 24)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

struct SizesPage: View {
    @State private var flavor = "Vanilla"
    var body: some View {
        VStack(spacing: 12) {
            ForEach(ControlSize.allCases, id: \.self) { size in
                HStack(spacing: 12) {
                    Button("Bordered") {}.buttonStyle(.bordered)
                    Button("Prominent") {}.buttonStyle(.borderedProminent)
                }
                .controlSize(size)
            }
            HStack(spacing: 12) {
                Button("Capsule") {}.buttonBorderShape(.capsule)
                Button("Rounded") {}.buttonBorderShape(.roundedRectangle)
                Button("Four") {}.buttonBorderShape(.roundedRectangle(radius: 4))
                Button { } label: { Image(systemName: "plus") }.buttonBorderShape(.circle)
            }
            .buttonStyle(.bordered)
            HStack(spacing: 12) {
                Button("Capsule") {}.buttonBorderShape(.capsule)
                Button("Rounded") {}.buttonBorderShape(.roundedRectangle)
                Button { } label: { Image(systemName: "plus") }.buttonBorderShape(.circle)
            }
            .buttonStyle(.borderedProminent)
            .controlSize(.large)
            HStack(spacing: 24) {
                Picker("Flavor", selection: $flavor) {
                    Text("Vanilla").tag("Vanilla")
                    Text("Mint").tag("Mint")
                }
                .menuIndicator(.visible)
                Picker("Flavor", selection: $flavor) {
                    Text("Vanilla").tag("Vanilla")
                    Text("Mint").tag("Mint")
                }
                .menuIndicator(.hidden)
            }
            .pickerStyle(.menu)
        }
        .padding(.horizontal, 16)
    }
}

struct RedactPage: View {
    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            VStack(alignment: .leading, spacing: 8) {
                Label("Placeholder", systemImage: "star.fill")
                Text("A redacted paragraph that wraps onto a second line of text.")
                Text("Unredacted").unredacted()
                HStack {
                    Image(systemName: "person.crop.circle")
                    Text("Footnote").font(.footnote)
                }
            }
            .redacted(reason: .placeholder)
            VStack(alignment: .leading, spacing: 8) {
                Text("Card 4242 4242").privacySensitive()
                Text("Public balance")
            }
            .redacted(reason: .privacy)
            Text("Not redacted 4242").privacySensitive()
        }
        .padding(.horizontal, 24)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

struct DarkPage: View {
    @Environment(\.colorScheme) private var scheme
    var body: some View {
        VStack(spacing: 12) {
            Text(scheme == .dark ? "Scheme: dark" : "Scheme: light")
            Button("Bordered") {}.buttonStyle(.bordered)
        }
        .preferredColorScheme(.dark)
    }
}
