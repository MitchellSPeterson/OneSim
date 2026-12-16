#if !os(WASI)
import Foundation
#endif

// Liquid Glass (iOS 26+). Wire format: docs/protocol.md section F.

public struct Glass: Equatable, @unchecked Sendable {
    var variant: String
    var tintColor: Color?
    var isInteractive = false
    public static let regular = Glass(variant: "regular")
    public static let clear = Glass(variant: "clear")
    public static let identity = Glass(variant: "identity")
    public func tint(_ color: Color?) -> Glass { var g = self; g.tintColor = color; return g }
    public func interactive(_ isEnabled: Bool = true) -> Glass { var g = self; g.isInteractive = isEnabled; return g }
    public static func == (lhs: Glass, rhs: Glass) -> Bool {
        lhs.variant == rhs.variant
            && lhs.isInteractive == rhs.isInteractive
            && _nodeEqual(lhs.tintColor?.json, rhs.tintColor?.json)
    }
}

private func _nodeEqual(_ a: Node?, _ b: Node?) -> Bool {
    switch (a, b) {
    case (nil, nil): return true
    case (let x?, let y?):
        return x.count == y.count && x.allSatisfy { k, v in y[k].map { _jsonEqual(v, $0) } ?? false }
    default: return false
    }
}

private func _jsonEqual(_ a: Any, _ b: Any) -> Bool {
    switch (a, b) {
    case (let x as Double, let y as Double): return x == y
    case (let x as String, let y as String): return x == y
    case (let x as Bool, let y as Bool): return x == y
    case (let x as [Double], let y as [Double]): return x == y
    case (let x as [Any], let y as [Any]): return x.count == y.count && zip(x, y).allSatisfy(_jsonEqual)
    case (let x as [String: Any], let y as [String: Any]): return _nodeEqual(x, y)
    default: return false
    }
}

public struct GlassEffectTransition: Equatable, Sendable {
    let raw: String
    public static let matchedGeometry = GlassEffectTransition(raw: "matchedGeometry")
    public static let materialize = GlassEffectTransition(raw: "materialize")
    public static let identity = GlassEffectTransition(raw: "identity")
}

func _glassNode<S: Shape>(_ glass: Glass, _ shape: S, isEnabled: Bool = true) -> Node {
    let sh: Node
    if let rr = shape as? RoundedRectangle {
        sh = ["shape": "rect", "cornerRadius": Double(rr.cornerSize.width)]
    } else if shape is Rectangle {
        sh = ["shape": "rect"]
    } else if shape is Circle {
        sh = ["shape": "circle"]
    } else if shape is Ellipse {
        sh = ["shape": "ellipse"]
    } else {
        sh = ["shape": "capsule"]
    }
    var g: Node = ["variant": isEnabled ? glass.variant : "identity", "shape": sh]
    if isEnabled, let t = glass.tintColor { g["tint"] = t.json }
    if isEnabled, glass.isInteractive { g["interactive"] = true }
    return ["glass": g]
}

struct _OptModifiedView<Content: View>: View, _Flattenable {
    typealias Body = Never
    var body: Never { fatalError() }
    let content: Content
    let modifier: () -> Node?
    func _children(_ path: String) -> [Node] {
        guard let mod = modifier() else { return _modTargets(content, path) }
        return _modTargets(content, path).map {
            var n = $0
            n["modifiers"] = ((n["modifiers"] as? [Node]) ?? []) + [mod]
            return n
        }
    }
}

extension View {
    public func glassEffect(_ glass: Glass = .regular) -> some View { glassEffect(glass, in: Capsule()) }
    public func glassEffect<S: Shape>(_ glass: Glass = .regular, in shape: S, isEnabled: Bool = true) -> some View {
        _modified { _glassNode(glass, shape, isEnabled: isEnabled) }
    }
    public func glassEffectID<ID: Hashable>(_ id: ID?, in namespace: Namespace.ID) -> some View {
        _OptModifiedView(content: self) {
            id.map { ["glassEffectID": ["id": "\($0)", "namespace": namespace.raw]] }
        }
    }
    public func glassEffectUnion<ID: Hashable>(id: ID?, namespace: Namespace.ID) -> some View {
        _OptModifiedView(content: self) {
            id.map { ["glassEffectUnion": ["id": "\($0)", "namespace": namespace.raw]] }
        }
    }
    public func glassEffectTransition(_ transition: GlassEffectTransition) -> some View {
        _modified { ["glassEffectTransition": transition.raw] }
    }
}

public struct GlassEffectContainer<Content: View>: View, _Flattenable {
    public typealias Body = Never
    public var body: Never { fatalError() }
    let spacing: Double?
    let content: Content
    public init(spacing: CGFloat? = nil, @ViewBuilder content: () -> Content) {
        self.spacing = spacing.map { Double($0) }
        self.content = content()
    }
    func _children(_ path: String) -> [Node] {
        var c: Node = ["id": path]
        if let spacing { c["spacing"] = spacing }
        let mod: Node = ["glassContainer": c]
        return SwiftUI._children(content, path).map {
            var n = $0
            n["modifiers"] = ((n["modifiers"] as? [Node]) ?? []) + [mod]
            return n
        }
    }
}

public struct GlassButtonStyle: PrimitiveButtonStyle {
    public init() {}
    public var _styleName: String? { "glass" }
    public func makeBody(configuration: Configuration) -> Never { fatalError() }
}
public struct GlassProminentButtonStyle: PrimitiveButtonStyle {
    public init() {}
    public var _styleName: String? { "glassProminent" }
    public func makeBody(configuration: Configuration) -> Never { fatalError() }
}
extension PrimitiveButtonStyle where Self == GlassButtonStyle { public static var glass: GlassButtonStyle { .init() } }
extension PrimitiveButtonStyle where Self == GlassProminentButtonStyle { public static var glassProminent: GlassProminentButtonStyle { .init() } }
