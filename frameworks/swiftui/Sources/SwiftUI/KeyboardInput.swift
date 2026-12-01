#if !os(WASI)
import Foundation
#endif

public struct KeyEquivalent: Hashable, Sendable, ExpressibleByExtendedGraphemeClusterLiteral {
    public var character: Character
    public init(_ character: Character) { self.character = character }
    public init(extendedGraphemeClusterLiteral value: Character) { self.init(value) }

    public static let upArrow: Self = "\u{f700}"
    public static let downArrow: Self = "\u{f701}"
    public static let leftArrow: Self = "\u{f702}"
    public static let rightArrow: Self = "\u{f703}"
    public static let escape: Self = "\u{1b}"
    public static let delete: Self = "\u{8}"
    public static let deleteForward: Self = "\u{f728}"
    public static let home: Self = "\u{f729}"
    public static let end: Self = "\u{f72b}"
    public static let pageUp: Self = "\u{f72c}"
    public static let pageDown: Self = "\u{f72d}"
    public static let clear: Self = "\u{f739}"
    public static let tab: Self = "\t"
    public static let space: Self = " "
    public static let `return`: Self = "\r"
}

public struct KeyboardShortcut: Hashable, Sendable {
    public struct Localization: Hashable, Sendable {
        private let mode: Int
        public static let automatic = Self(mode: 0)
        public static let withoutMirroring = Self(mode: 1)
        public static let custom = Self(mode: 2)
    }
    public var key: KeyEquivalent
    public var modifiers: EventModifiers
    public var localization: Localization

    public init(_ key: KeyEquivalent, modifiers: EventModifiers = .command) {
        self.init(key, modifiers: modifiers, localization: .automatic)
    }
    public init(_ key: KeyEquivalent, modifiers: EventModifiers = .command, localization: Localization) {
        self.key = key
        self.modifiers = modifiers
        self.localization = localization
    }
    public static let defaultAction = Self(.return, modifiers: [])
    public static let cancelAction = Self(.escape, modifiers: [])

    func matches(_ press: KeyPress) -> Bool {
        let expected = String(key.character)
        let actual = String(press.key.character)
        return modifiers == press.modifiers && expected.lowercased() == actual.lowercased()
    }
}

public struct KeyPress: Sendable, CustomDebugStringConvertible {
    public struct Phases: OptionSet, Sendable, CustomDebugStringConvertible {
        public let rawValue: Int
        public init(rawValue: Int) { self.rawValue = rawValue }
        public static let down = Self(rawValue: 1)
        public static let `repeat` = Self(rawValue: 2)
        public static let up = Self(rawValue: 4)
        public static let all = Self(rawValue: .max)
        public var debugDescription: String {
            [(.down, "down"), (.repeat, "repeat"), (.up, "up")]
                .compactMap { (phase: Self, name: String) in contains(phase) ? name : nil }.joined(separator: ", ")
        }
    }
    public enum Result: Sendable, Hashable { case handled, ignored }
    public let phase: Phases
    public let key: KeyEquivalent
    public let characters: String
    public let modifiers: EventModifiers
    public var debugDescription: String { "KeyPress(\(phase), \(key.character), \(characters.debugDescription), \(modifiers.rawValue))" }
}

private struct _KeyboardShortcutKey: EnvironmentKey { static let defaultValue: KeyboardShortcut? = nil }

extension EnvironmentValues {
    public var keyboardShortcut: KeyboardShortcut? { self[_KeyboardShortcutKey.self] }
}

extension View {
    public func keyboardShortcut(_ key: KeyEquivalent, modifiers: EventModifiers = .command) -> some View {
        keyboardShortcut(KeyboardShortcut(key, modifiers: modifiers))
    }

    public func keyboardShortcut(_ key: KeyEquivalent, modifiers: EventModifiers = .command,
                                 localization: KeyboardShortcut.Localization) -> some View {
        keyboardShortcut(KeyboardShortcut(key, modifiers: modifiers, localization: localization))
    }

    public func keyboardShortcut(_ shortcut: KeyboardShortcut) -> some View { keyboardShortcut(Optional(shortcut)) }

    public func keyboardShortcut(_ shortcut: KeyboardShortcut?) -> some View {
        _SwiftInputView(content: _CtxView(content: self) { $0.envObjects[ObjectIdentifier(_KeyboardShortcutKey.self)] = shortcut as Any },
                        register: { node in
            guard let shortcut, let action = _actionId(node) else { return .init() }
            return .init(shortcut: (shortcut, action))
        })
    }

    public func onKeyPress(_ key: KeyEquivalent, action: @escaping () -> KeyPress.Result) -> some View {
        onKeyPress(key, phases: [.down, .repeat]) { _ in action() }
    }

    public func onKeyPress(_ key: KeyEquivalent, phases: KeyPress.Phases,
                           action: @escaping (KeyPress) -> KeyPress.Result) -> some View {
        onKeyPress(keys: [key], phases: phases, action: action)
    }

    public func onKeyPress(keys: Set<KeyEquivalent>, phases: KeyPress.Phases = [.down, .repeat],
                           action: @escaping (KeyPress) -> KeyPress.Result) -> some View {
        onKeyPress(phases: phases) { keys.contains($0.key) ? action($0) : .ignored }
    }

    #if !os(WASI)
    public func onKeyPress(characters: CharacterSet, phases: KeyPress.Phases = [.down, .repeat],
                           action: @escaping (KeyPress) -> KeyPress.Result) -> some View {
        onKeyPress(phases: phases) { press in
            let scalars = press.characters.unicodeScalars
            return !scalars.isEmpty && scalars.allSatisfy(characters.contains) ? action(press) : .ignored
        }
    }
    #endif

    public func onKeyPress(phases: KeyPress.Phases = [.down, .repeat],
                           action: @escaping (KeyPress) -> KeyPress.Result) -> some View {
        _SwiftInputView(content: self, register: { _ in
            .init(key: { phases.contains($0.phase) ? action($0) : .ignored })
        })
    }
}
