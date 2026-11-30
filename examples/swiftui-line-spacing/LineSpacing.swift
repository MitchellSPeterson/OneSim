import SwiftUI

@main
struct LineSpacingApp: App {
    var body: some Scene { WindowGroup { LineSpacingScreen() } }
}

struct LineSpacingScreen: View {
    var body: some View {
        VStack(alignment: .leading, spacing: 24) {
            Text("Default\nSecond line\nThird line")
            Text("Spaced\nSecond line\nThird line").lineSpacing(12)
            Text("Nested\nSecond line\nThird line").environment(\.lineSpacing, 6)
        }.padding(24)
    }
}
