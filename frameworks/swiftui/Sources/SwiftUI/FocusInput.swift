#if !os(WASI)
import Foundation
#endif

public struct FocusInteractions: OptionSet, Sendable {
    public let rawValue: Int
    public init(rawValue: Int) { self.rawValue = rawValue }
    public static let activate = Self(rawValue: 1)
    public static let edit = Self(rawValue: 2)
    public static var automatic: Self { [.activate, .edit] }
}

public struct DefaultFocusEvaluationPriority: Sendable {
    let appliesToNavigation: Bool
    public static let automatic = Self(appliesToNavigation: false)
    public static let userInitiated = Self(appliesToNavigation: true)
}

private struct _FocusEffectEnabled: EnvironmentKey { static let defaultValue = true }

extension EnvironmentValues {
    public var isFocusEffectEnabled: Bool {
        get { self[_FocusEffectEnabled.self] }
        set { self[_FocusEffectEnabled.self] = newValue }
    }
}

extension View {
    public func focusable(_ isFocusable: Bool = true) -> some View {
        focusable(isFocusable, interactions: .automatic)
    }

    public func focusable(_ isFocusable: Bool = true, interactions: FocusInteractions) -> some View {
        _FocusInputView(content: self, enabled: isFocusable && !interactions.isEmpty, onChange: nil)
    }

    @_disfavoredOverload
    public func focusable(_ isFocusable: Bool = true, onFocusChange: @escaping (Bool) -> Void = { _ in }) -> some View {
        _FocusInputView(content: self, enabled: isFocusable, onChange: onFocusChange)
    }

    public func defaultFocus<V: Hashable>(_ binding: FocusState<V>.Binding, _ value: V,
                                          priority: DefaultFocusEvaluationPriority = .automatic) -> some View {
        _DefaultFocusView(content: self, binding: binding.state, value: value, priority: priority)
    }

    public func focusEffectDisabled(_ disabled: Bool = true) -> some View {
        environment(\.isFocusEffectEnabled, !disabled)
    }
}

private struct _DefaultFocusView<Content: View, Value: Hashable>: View, _Flattenable {
    let content: Content
    let binding: FocusState<Value>
    let value: Value
    let priority: DefaultFocusEvaluationPriority
    var body: Never { fatalError() }

    func _children(_ path: String) -> [Node] {
        let rt = _Runtime.shared
        let scope = path + "/defaultFocus/"
        let preferred = binding.target(value)
        if priority.appliesToNavigation && rt.pageIsActive {
            rt.swiftInput.navigationDefaults.append((scope, preferred))
        }
        rt.noteLifecycle(path + "#defaultFocus", {
            guard binding.isReset, rt.textFocus.contains(where: { id, bindings in
                id.hasPrefix(scope) && bindings.contains(where: { $0.matches(preferred) })
            }) else { return }
            preferred.focus()
        }, nil)
        return SwiftUI._children(content, scope + "0")
    }
}

private struct _FocusInputView<Content: View>: View, _Primitive {
    let content: Content
    let enabled: Bool
    let onChange: ((Bool) -> Void)?
    var body: Never { fatalError() }

    func _emit(_ path: String) -> Node {
        let rt = _Runtime.shared
        let active = enabled && !rt.disabled && rt.pageIsActive
        let bindings = rt.textInput.focus
        let focused = active && (bindings.isEmpty ? rt.swiftInput.focus == path : bindings.contains { $0.isFocused() })
        if active {
            rt.swiftInput.register(path, .init(focus: true, focused: focused, bindings: bindings))
            if !bindings.isEmpty { rt.textFocus[path] = bindings }
            if focused { rt.swiftInput.publishFocus() }
        }
        if let onChange {
            rt.noteChange(path + "#focus", focused, initial: false) { _, value in onChange(value) }
        }
        let previous = rt.swiftInput.scopedFocus
        rt.swiftInput.scopedFocus = focused
        defer { rt.swiftInput.scopedFocus = previous }
        var node = _eval(content, path + "/focus")
        if active { _stampSwiftInput(&node, path, .init(focus: true)) }
        return node
    }
}

public protocol FocusedValueKey {
    associatedtype Value
}

public struct FocusedValues: Equatable {
    fileprivate final class Entry {
        let value: Any?
        init(_ value: Any?) { self.value = value }
    }
    fileprivate var values: [ObjectIdentifier: Entry] = [:]

    public subscript<Key: FocusedValueKey>(_ key: Key.Type) -> Key.Value? {
        get { values[ObjectIdentifier(key)]?.value as? Key.Value }
        set { values[ObjectIdentifier(key)] = Entry(newValue) }
    }

    public static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.values.count == rhs.values.count && lhs.values.allSatisfy { key, value in
            guard let other = rhs.values[key] else { return false }
            if value === other { return true }
            if let comparable = value.value as? any Equatable { return equals(comparable, other.value) }
            return value.value == nil && other.value == nil
        }
    }

    private static func equals<T: Equatable>(_ value: T, _ other: Any?) -> Bool { value == (other as? T) }
}

@propertyWrapper
public struct FocusedValue<Value> {
    private let read: (FocusedValues) -> Value?
    public init(_ keyPath: KeyPath<FocusedValues, Value?>) { read = { $0[keyPath: keyPath] } }
    public init(_ objectType: Value.Type) where Value: AnyObject & Observable {
        read = { $0[_FocusedObjectKey<Value>.self] }
    }
    public var wrappedValue: Value? { read(_Runtime.shared.swiftInput.values) }
}

@propertyWrapper
public struct FocusedBinding<Value> {
    let value: FocusedValue<Binding<Value>>
    public init(_ keyPath: KeyPath<FocusedValues, Binding<Value>?>) { value = FocusedValue(keyPath) }
    public var wrappedValue: Value? {
        get { value.wrappedValue?.wrappedValue }
        nonmutating set { if let newValue { value.wrappedValue?.wrappedValue = newValue } }
    }
    public var projectedValue: Binding<Value?> {
        Binding(get: { wrappedValue }, set: { wrappedValue = $0 })
    }
}

private struct _FocusedObjectKey<Object: AnyObject>: FocusedValueKey { typealias Value = Object }

@propertyWrapper
public struct FocusedObject<ObjectType: ObservableObject> {
    @dynamicMemberLookup
    public struct Wrapper {
        let object: ObjectType
        public subscript<V>(dynamicMember path: ReferenceWritableKeyPath<ObjectType, V>) -> Binding<V> {
            Binding(get: { object[keyPath: path] }, set: { object[keyPath: path] = $0 })
        }
    }
    public init() {}
    public var wrappedValue: ObjectType? { _Runtime.shared.swiftInput.values[_FocusedObjectKey<ObjectType>.self] }
    public var projectedValue: Wrapper? { wrappedValue.map { Wrapper(object: $0) } }
}

extension View {
    public func focusedValue<V>(_ keyPath: WritableKeyPath<FocusedValues, V?>, _ value: V) -> some View {
        focusedValue(keyPath, Optional(value))
    }
    public func focusedValue<V>(_ keyPath: WritableKeyPath<FocusedValues, V?>, _ value: V?) -> some View {
        _FocusedPublisher(content: self, scene: false) { $0[keyPath: keyPath] = value }
    }
    public func focusedSceneValue<V>(_ keyPath: WritableKeyPath<FocusedValues, V?>, _ value: V) -> some View {
        focusedSceneValue(keyPath, Optional(value))
    }
    public func focusedSceneValue<V>(_ keyPath: WritableKeyPath<FocusedValues, V?>, _ value: V?) -> some View {
        _FocusedPublisher(content: self, scene: true) { $0[keyPath: keyPath] = value }
    }
    public func focusedValue<T: AnyObject & Observable>(_ object: T?) -> some View {
        _FocusedPublisher(content: self, scene: false) { $0[_FocusedObjectKey<T>.self] = object }
    }
    public func focusedSceneValue<T: AnyObject & Observable>(_ object: T?) -> some View {
        _FocusedPublisher(content: self, scene: true) { $0[_FocusedObjectKey<T>.self] = object }
    }
    public func focusedObject<T: ObservableObject>(_ object: T) -> some View { focusedObject(Optional(object)) }
    public func focusedObject<T: ObservableObject>(_ object: T?) -> some View {
        _FocusedPublisher(content: self, scene: false) { $0[_FocusedObjectKey<T>.self] = object }
    }
    public func focusedSceneObject<T: ObservableObject>(_ object: T) -> some View { focusedSceneObject(Optional(object)) }
    public func focusedSceneObject<T: ObservableObject>(_ object: T?) -> some View {
        _FocusedPublisher(content: self, scene: true) { $0[_FocusedObjectKey<T>.self] = object }
    }
}

private struct _FocusedPublisher<Content: View>: View, _Flattenable {
    let content: Content
    let scene: Bool
    let apply: (inout FocusedValues) -> Void
    var body: Never { fatalError() }

    func _children(_ path: String) -> [Node] {
        let rt = _Runtime.shared
        guard rt.pageIsActive else { return SwiftUI._children(content, path) }
        rt.swiftInput.publishedValues = true
        if scene {
            apply(&rt.swiftInput.sceneValues)
            return SwiftUI._children(content, path)
        }
        let previous = rt.swiftInput.localValues
        apply(&rt.swiftInput.localValues)
        if rt.swiftInput.scopedFocus { rt.swiftInput.publishFocus() }
        defer { rt.swiftInput.localValues = previous }
        return SwiftUI._children(content, path)
    }
}

extension _SwiftInputState {
    func publishFocus() {
        focusValues.values.merge(localValues.values) { _, inner in inner }
    }

    func updateValues() {
        values = sceneValues
        values.values.merge(focusValues.values) { _, focused in focused }
    }
}
