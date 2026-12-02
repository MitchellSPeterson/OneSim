import SwiftUI

// List row and section modifiers: listRowBackground, listRowInsets, listRowSeparator(Tint), listSectionSeparator,
// listRowSpacing, listSectionSpacing, headerProminence, sectionActions, deleteDisabled, moveDisabled and
// \.defaultMinListRowHeight. Builds unchanged against Apple's SwiftUI (scripts/build-ios-sim.sh); the reference states
// are in tests/fixtures/ios27/swiftui-list-rows-ios/ (iOS 27.2) and tests/fixtures/swiftui-list-rows-ios/ (iOS 26.5).

@main
struct ListRowsApp: App {
    var body: some Scene {
        WindowGroup { ListRowsHome() }
    }
}

struct ListRowsHome: View {
    var body: some View {
        NavigationStack {
            List {
                NavigationLink("Rows") { RowsScreen() }
                NavigationLink("Separators") { SeparatorsScreen() }
                NavigationLink("Plain") { PlainScreen() }
                NavigationLink("Spacing") { SpacingScreen() }
                NavigationLink("Tall") { HeightsScreen(minHeight: 80) }
                NavigationLink("Short") { HeightsScreen(minHeight: 20) }
                NavigationLink("Edit") { EditScreen() }
            }
            .navigationTitle("List Rows")
        }
    }
}

struct RowsScreen: View {
    var body: some View {
        List {
            Section("Backgrounds") {
                Text("Yellow").listRowBackground(Color.yellow)
                Text("Capsule").listRowBackground(Capsule().fill(Color.blue.opacity(0.3)).padding(6))
                Text("No background").listRowBackground(Optional<Color>.none)
            }
            Section("Insets") {
                Color.orange.listRowInsets(EdgeInsets())
                Text("Leading 60").listRowInsets(EdgeInsets(top: 0, leading: 60, bottom: 0, trailing: 0))
                Text("Default insets").listRowInsets(nil)
                Text("Top and bottom 24").listRowInsets(.vertical, 24)
                Text("Leading 0").listRowInsets(.leading, 0)
            }
            Section {
                Text("Increased")
            } header: {
                Text("Prominent")
            }
            .headerProminence(.increased)
        }
        .navigationTitle("Rows")
        .navigationBarTitleDisplayMode(.inline)
    }
}

struct SeparatorsScreen: View {
    var body: some View {
        List {
            Section("Rows") {
                Text("Default")
                Text("Hidden below").listRowSeparator(.hidden, edges: .bottom)
                Text("After hidden")
                Text("Red tint").listRowSeparatorTint(.red)
                Text("Green above").listRowSeparatorTint(.green, edges: .top)
                Text("Hidden").listRowSeparator(.hidden)
                Text("Last")
            }
            Section("Sections") {
                Text("One").listRowSeparator(.visible, edges: .top)
                Text("Two").listRowSeparatorTint(nil)
            }
            .listSectionSeparator(.visible)
        }
        .navigationTitle("Separators")
        .navigationBarTitleDisplayMode(.inline)
    }
}

struct PlainScreen: View {
    var body: some View {
        List {
            Section("Default") {
                Text("Alpha")
                Text("Beta")
            }
            Section("Hidden section lines") {
                Text("Gamma")
                Text("Delta")
            }
            .listSectionSeparator(.hidden)
            Section("Top hidden") {
                Text("Epsilon")
                Text("Zeta").listRowSeparator(.hidden, edges: .bottom)
            }
            .listSectionSeparator(.hidden, edges: .top)
            Section("Visible") {
                Text("Eta").listRowSeparator(.visible, edges: .top)
                Text("Theta").listRowSeparatorTint(.blue, edges: .bottom)
            }
            .listSectionSeparator(.visible, edges: .bottom)
        }
        .listStyle(.plain)
        .navigationTitle("Plain")
        .navigationBarTitleDisplayMode(.inline)
    }
}

struct SpacingScreen: View {
    var body: some View {
        List {
            Section("Spaced rows") {
                Text("A")
                Text("B")
            }
            Section("Compact") {
                Text("C")
            }
            Section("Custom 40") {
                Text("D")
            }
            .listSectionSpacing(40)
            Section("After 40") {
                Text("E")
            }
            Section("Custom 10") {
                Text("F")
            }
            .listSectionSpacing(10)
            Section("Last") {
                Text("G")
            }
        }
        .listRowSpacing(8)
        .listSectionSpacing(.compact)
        .navigationTitle("Spacing")
        .navigationBarTitleDisplayMode(.inline)
    }
}

struct MinHeightLabel: View {
    @Environment(\.defaultMinListRowHeight) private var minHeight
    var body: some View { Text("Minimum \(Int(minHeight))") }
}

struct HeightsScreen: View {
    let minHeight: CGFloat
    @Environment(\.defaultMinListRowHeight) private var outer

    var body: some View {
        List {
            Section("Default \(Int(outer))") {
                MinHeightLabel()
                Text("Row")
                Text("Two\nlines")
                Image(systemName: "star.fill")
            }
        }
        .environment(\.defaultMinListRowHeight, minHeight)
        .navigationTitle(minHeight > 44 ? "Tall" : "Short")
        .navigationBarTitleDisplayMode(.inline)
    }
}

struct EditScreen: View {
    @State private var names = ["Anna", "Ben", "Chloe", "Dev"]

    var body: some View {
        List {
            Section {
                ForEach(names, id: \.self) { n in
                    Text(n)
                        .deleteDisabled(n == "Ben")
                        .moveDisabled(n == "Chloe")
                }
                .onDelete { names.remove(atOffsets: $0) }
                .onMove { names.move(fromOffsets: $0, toOffset: $1) }
            }
            Section("Actions") {
                Text("Item")
            }
            .sectionActions {
                Button("Add item") {}
            }
            Section {
                EditButton()
            }
        }
        .navigationTitle("Edit")
        .navigationBarTitleDisplayMode(.inline)
    }
}
