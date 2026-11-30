import SwiftUI

@main
struct RefreshApp: App {
    var body: some Scene {
        WindowGroup {
            List(1...20, id: \.self) { index in
                Text("Message \(index)")
            }
            .listStyle(.plain)
            .refreshable {
                try? await Task.sleep(for: .seconds(30))
            }
        }
    }
}
