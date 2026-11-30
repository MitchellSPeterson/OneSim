import SwiftUI

private struct PresentationProbe: View {
    @Environment(\.isPresented) var presented
    @Environment(\.presentationMode) var mode
    var body: some View {
        VStack {
            Text("Presented: \(presented) \(mode.wrappedValue.isPresented)")
            Button("Dismiss") { mode.wrappedValue.dismiss() }
        }
    }
}

private struct FocusProbe: View {
    @Environment(\.isFocused) var focused
    var body: some View { Text("Focused: \(focused)") }
}

struct EnvironmentPresentationLab: View {
    @State private var sheet = false
    @FocusState private var focus: Bool
    var body: some View {
        NavigationStack {
            VStack {
                PresentationProbe()
                FocusProbe().focused($focus)
                Button("Focus") { focus = true }
                Button("Sheet") { sheet = true }.sheet(isPresented: $sheet) { PresentationProbe() }
                NavigationLink("Push") { PresentationProbe() }
            }
        }
    }
}
