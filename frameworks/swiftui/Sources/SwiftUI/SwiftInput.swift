#if !os(WASI)
import Foundation
#endif

struct _SwiftInputHandler {
    var hover: ((Bool) -> Void)?
    var continuousHover: ((CGPoint?, CGPoint?) -> Void)?
    var focus = false
    var focused = false
    var bindings: [_TextFocus] = []
    var key: ((KeyPress) -> KeyPress.Result)?
    var shortcut: (KeyboardShortcut, UInt64)?
    var pencilTap: ((PencilDoubleTapGestureValue) -> Void)?
    var pencilSqueeze: ((PencilSqueezeGesturePhase) -> Void)?

    var isHover: Bool { hover != nil || continuousHover != nil }
    var isKeyboard: Bool { key != nil || shortcut != nil }
    var isPencil: Bool { pencilTap != nil || pencilSqueeze != nil }

    func leave() {
        hover?(false)
        continuousHover?(nil, nil)
    }
}

struct _SwiftInputView<Content: View>: View, _Primitive {
    let content: Content
    let register: (Node) -> _SwiftInputHandler
    var body: Never { fatalError() }

    func _emit(_ path: String) -> Node {
        let rt = _Runtime.shared
        var node = _eval(content, path + "/input")
        guard !rt.disabled, rt.pageIsActive else { return node }
        let handler = register(node)
        if handler.isHover || handler.isKeyboard || handler.isPencil {
            rt.swiftInput.register(path, handler)
            _stampSwiftInput(&node, path, handler)
        }
        return node
    }
}

func _stampSwiftInput(_ node: inout Node, _ path: String, _ handler: _SwiftInputHandler) {
    let target: Node = ["id": path, "hover": handler.isHover, "focus": handler.focus, "keyboard": handler.isKeyboard,
                        "pencil_tap": handler.pencilTap != nil, "pencil_squeeze": handler.pencilSqueeze != nil]
    node["modifiers"] = ((node["modifiers"] as? [Node]) ?? []) + [["swiftInput": target]]
}

final class _SwiftInputState {
    private var handlers: [String: _SwiftInputHandler] = [:]
    private var hovered: [String] = []
    var focus: String?
    var scopedFocus = false
    var navigationDefaults: [(scope: String, target: _TextFocus)] = []
    var localValues = FocusedValues()
    var focusValues = FocusedValues()
    var sceneValues = FocusedValues()
    var values = FocusedValues()
    var publishedValues = false

    func register(_ id: String, _ handler: _SwiftInputHandler) { handlers[id] = handler }

    func begin() {
        handlers.removeAll(keepingCapacity: true)
        navigationDefaults.removeAll(keepingCapacity: true)
        localValues = FocusedValues()
        focusValues = FocusedValues()
        sceneValues = FocusedValues()
        publishedValues = false
    }

    func removalCallbacks(previous: [String: _SwiftInputHandler]) -> [() -> Void] {
        if let focus, handlers[focus]?.focus != true { self.focus = nil }
        let removed = hovered.filter { handlers[$0]?.isHover != true }
        hovered.removeAll { handlers[$0]?.isHover != true }
        return removed.compactMap { id in previous[id].map { handler in { handler.leave() } } }
    }

    var registered: [String: _SwiftInputHandler] { handlers }

    func handle(_ event: Node) -> Bool {
        switch event["kind"] as? String {
        case "hover":
            let targets = event["targets"] as? [Node] ?? []
            let ids = targets.compactMap { $0["id"] as? String }.filter { handlers[$0]?.isHover == true }
            let next = Set(ids)
            for id in hovered where !next.contains(id) { handlers[id]?.leave() }
            let previous = Set(hovered)
            hovered = ids
            let global = CGPoint(x: _f64(event["x"]), y: _f64(event["y"]))
            for target in targets {
                guard let id = target["id"] as? String, let handler = handlers[id] else { continue }
                if !previous.contains(id) { handler.hover?(true) }
                handler.continuousHover?(CGPoint(x: _f64(target["x"]), y: _f64(target["y"])), global)
            }
            return !ids.isEmpty
        case "focus":
            return setFocus(event["target"] as? String)
        case "key":
            return key(event)
        case "pencil":
            return pencil(event)
        default:
            return false
        }
    }

    private func setFocus(_ id: String?) -> Bool {
        let rt = _Runtime.shared
        let target = id.flatMap { handlers[$0] }
        if let target, !target.focus { return false }
        if id != nil && target == nil { return false }
        if id == nil && !handlers.values.contains(where: { $0.focused }) { return false }
        for (path, handler) in handlers where path != id && handler.focused {
            handler.bindings.forEach { $0.blur() }
        }
        focus = target?.bindings.isEmpty == true ? id : nil
        if let id, let target {
            for (path, bindings) in rt.textFocus where path != id { bindings.forEach { $0.blur() } }
            var identities = Set<ObjectIdentifier>()
            for binding in target.bindings where identities.insert(binding.identity).inserted { binding.focus() }
        }
        rt.markDirty()
        return true
    }

    private func key(_ event: Node) -> Bool {
        guard let key = event["key"] as? String, key.count == 1, let character = key.first else { return false }
        let phase: KeyPress.Phases
        switch event["phase"] as? String {
        case "down": phase = .down
        case "repeat": phase = .repeat
        case "up": phase = .up
        default: return false
        }
        let press = KeyPress(phase: phase, key: KeyEquivalent(character),
                             characters: event["characters"] as? String ?? "",
                             modifiers: EventModifiers(rawValue: event["modifiers"] as? Int ?? 0))
        let targets = event["targets"] as? [String] ?? []
        let focusable = event["focusable"] as? [String] ?? []
        let textFocus = event["text_focus"] as? String
        let activeFocus = focusable.first { handlers[$0]?.focused == true }
        if let focus = textFocus ?? activeFocus {
            for id in targets.reversed() {
                let attachedToFocus = textFocus == nil && id.hasPrefix(focus + "/focus")
                    && id.dropFirst(focus.count).split(separator: "/").allSatisfy { $0 == "focus" || $0 == "input" }
                guard attachedToFocus || focus.hasPrefix(id + "/") else { continue }
                if handlers[id]?.key?(press) == .handled { return true }
            }
        }
        if phase != .up {
            for id in targets {
                guard let (shortcut, action) = handlers[id]?.shortcut, shortcut.matches(press),
                      let dispatch = _Runtime.shared.actions[action] else { continue }
                dispatch()
                return true
            }
        }
        if phase == .down, press.key == .tab, textFocus == nil, !focusable.isEmpty,
           press.modifiers.subtracting(.shift).isEmpty {
            let order = press.modifiers.contains(.shift) ? Array(focusable.reversed()) : focusable
            let next = activeFocus.flatMap { order.firstIndex(of: $0) }.map { ($0 + 1) % order.count } ?? 0
            let candidate = order[next]
            if let preference = navigationDefaults.reversed().first(where: {
                candidate.hasPrefix($0.scope) && activeFocus?.hasPrefix($0.scope) != true
            }), let preferred = order.first(where: { id in
                id.hasPrefix(preference.scope) && handlers[id]?.bindings.contains { $0.matches(preference.target) } == true
            }) {
                return setFocus(preferred)
            }
            return setFocus(candidate)
        }
        return false
    }

    private func pencil(_ event: Node) -> Bool {
        guard let id = event["target"] as? String, let handler = handlers[id] else { return false }
        let pose = PencilHoverPose(event["pose"] as? Node)
        switch event["phase"] as? String {
        case "double_tap":
            guard let tap = handler.pencilTap else { return false }
            tap(PencilDoubleTapGestureValue(hoverPose: pose))
        case "active", "ended", "failed":
            guard let squeeze = handler.pencilSqueeze else { return false }
            let value = PencilSqueezeGestureValue(hoverPose: pose)
            switch event["phase"] as? String {
            case "active": squeeze(.active(value))
            case "ended": squeeze(.ended(value))
            default: squeeze(.failed)
            }
        default: return false
        }
        return true
    }
}
