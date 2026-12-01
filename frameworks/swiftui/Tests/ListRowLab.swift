import SwiftUI

// List row and section traits over the guest wire (list_rows_test.py): every overload, inner-wins merging, resets,
// traits on ForEach / Group / Section, delete and move opt-outs in and out of edit mode, section actions, spacing,
// header prominence and the default minimum row height.
struct ListRowLab: View {
    @State private var names = ["Anna", "Ben", "Chloe", "Dev"]
    @State private var log = ""
    @State private var open = true
    @Environment(\.defaultMinListRowHeight) private var outerMin

    var body: some View {
        List {
            Section {
                ForEach(names, id: \.self) { n in
                    Text(n)
                        .deleteDisabled(n == "Ben")
                        .moveDisabled(n == "Chloe")
                }
                .onDelete { names.remove(atOffsets: $0); log += "del " }
                .onMove { names.move(fromOffsets: $0, toOffset: $1); log += "move " }
                .deleteDisabled(false)
            } header: {
                Text("Edit")
            }
            Section("Traits") {
                Text("bg").listRowBackground(Color.red)
                Text("bg-reset").listRowBackground(Color.red).listRowBackground(Optional<Color>.none)
                Text("inner-wins").listRowInsets(EdgeInsets(top: 1, leading: 2, bottom: 3, trailing: 4)).listRowInsets(.leading, 9)
                Text("nil-inner").listRowBackground(Optional<Color>.none).listRowBackground(Color.red)
                Text("edges").listRowInsets(.vertical, 5).listRowInsets(.top, nil)
                Text("edges-fill").listRowInsets(.top, 5).listRowInsets([.top, .leading], 6)
                Text("insets-nil").listRowInsets(.all, 7).listRowInsets(nil)
                Text("insets-zero").listRowInsets(EdgeInsets())
                Text("section-sep").listSectionSeparator(.hidden, edges: .top)
            }
            Section("More") {
                Text("sep").listRowSeparator(.hidden, edges: .bottom).listRowSeparator(.visible, edges: .top)
                Text("sep-auto").listRowSeparator(.hidden).listRowSeparator(.automatic)
                Text("auto-inner").listRowSeparator(.automatic).listRowSeparator(.hidden)
                Text("tint").listRowSeparatorTint(.red, edges: .top).listRowSeparatorTint(nil, edges: .top).listRowSeparatorTint(.blue, edges: .bottom)
                Group {
                    Text("g1")
                    Text("g2")
                }
                .listRowBackground(Color.green)
                Text("deep").listRowInsets(EdgeInsets()).padding(1)
                HStack { Text("inner").listRowBackground(Color.blue) }
            }
            Section("Spacing") {
                Text("s")
                MinHeightProbe()
            }
            .listSectionSpacing(.compact)
            .headerProminence(.increased)
            .listSectionSeparator(.visible, edges: .bottom)
            .listRowSeparatorTint(.orange)
            Section("Custom") { Text("c") }.listSectionSpacing(12.5)
            Section("Default") { Text("d") }.listSectionSpacing(.default)
            Section(isExpanded: $open) {
                Text("x")
            } header: {
                Text("Fold")
            }
            .sectionActions {
                Button("Act") { log += "act " }
            }
            Section("Many actions") {
                Text("y")
            }
            .sectionActions {
                Button("Act2") {}
                Text("t2")
            }
            Section("Status") {
                Text("log \(log)")
                Text("outer \(Int(outerMin))")
                EditButton()
                Button("fold") { open.toggle() }
            }
        }
        .listRowSpacing(4)
        .environment(\.defaultMinListRowHeight, 30)
    }
}

struct MinHeightProbe: View {
    @Environment(\.defaultMinListRowHeight) private var minHeight
    @Environment(\.headerProminence) private var prominence
    var body: some View { Text("minh \(Int(minHeight)) \(prominence == .increased ? "inc" : "std")") }
}
