import Foundation
import SwiftUI

private enum NameKey: FocusedValueKey { typealias Value = String }
private enum EditKey: FocusedValueKey { typealias Value = Binding<String> }

extension FocusedValues {
    fileprivate var name: String? {
        get { self[NameKey.self] }
        set { self[NameKey.self] = newValue }
    }

    fileprivate var edit: Binding<String>? {
        get { self[EditKey.self] }
        set { self[EditKey.self] = newValue }
    }
}

private final class Model: SwiftUI.ObservableObject {
    @SwiftUI.Published var name = "object"
}

@Observable private final class Observed {
    var name = "observed"
}

struct SwiftInputLab: View {
    private enum Field: Hashable { case a, b }
    @FocusState private var focus: Field?
    @FocusedValue(\.name) private var name
    @FocusedBinding(\.edit) private var edit
    @FocusedObject private var object: Model?
    @FocusedValue(Observed.self) private var observed
    @StateObject private var model = Model()
    @State private var observable = Observed()
    @State private var value = "0"
    @State private var text = ""
    @State private var keys: [String] = []
    @State private var hover: [String] = []
    @State private var pencil: [String] = []
    @State private var show = true

    var body: some View {
        VStack {
            Text("focused=\(name ?? "-")/\(edit ?? "-")/\(object?.name ?? "-")/\(observed?.name ?? "-")")
            Text("keys=\(keys.joined(separator: ","))")
            Text("hover=\(hover.joined(separator: ","))")
            Text("pencil=\(pencil.joined(separator: ","))")
            Text("input=\(text)")
            VStack {
                if show {
                    Text("Focus A")
                        .onKeyPress(keys: ["🧑🏾‍💻"], phases: .all) { press in
                            keys.append("\(press.phase):\(press.characters):\(press.modifiers.rawValue)")
                            return .handled
                        }
                        .focusable()
                        .focused($focus, equals: .a)
                        .focusedValue(\.name, "A")
                        .focusedValue(\.edit, $value)
                        .focusedObject(model)
                        .focusedValue(observable)
                }
                Text("Focus B")
                    .focusable()
                    .focused($focus, equals: .b)
                    .focusedValue(\.name, nil)
                Text("Disabled")
                    .focusable()
                    .disabled(true)
            }
            .defaultFocus($focus, .a)
            TextField("Editable", text: $text)
                .onKeyPress("x") {
                    keys.append("consumed")
                    return .handled
                }
                .onKeyPress(characters: .letters) { _ in
                    keys.append("letter")
                    return .ignored
                }
            Button("Edit focused") {
                $edit.wrappedValue = nil
                edit = "changed"
                $object?.name.wrappedValue = "changed-object"
            }
            .keyboardShortcut("e", modifiers: [.command, .shift], localization: .withoutMirroring)
            Button("Hide focus") { show = false }
                .keyboardShortcut(.cancelAction)
            Text("Hover and Pencil")
                .onHover { hover.append($0 ? "enter" : "exit") }
                .onContinuousHover { phase in
                    switch phase {
                    case .active(let location): hover.append("at-\(Int(location.x))")
                    case .ended: hover.append("end")
                    }
                }
                .onPencilDoubleTap { pencil.append("tap-\(Int($0.hoverPose?.location.x ?? -1))") }
                .onPencilSqueeze { phase in
                    switch phase {
                    case .active: pencil.append("active")
                    case .ended: pencil.append("ended")
                    case .failed: pencil.append("failed")
                    }
                }
        }
        .focusedSceneValue(\.name, "Scene")
    }
}
