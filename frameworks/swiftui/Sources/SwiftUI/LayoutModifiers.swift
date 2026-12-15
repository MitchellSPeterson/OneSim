#if !os(WASI)
import Foundation
import CoreGraphics
#endif

// Layout, safe-area and hit-testing modifiers and coordinate spaces (protocol section AA).

// MARK: - Supporting types

/// Safe-area regions a view can ignore: the container's (bars, the screen edges) and the keyboard's.
public struct SafeAreaRegions: OptionSet, Sendable {
    public let rawValue: UInt
    public init(rawValue: UInt) { self.rawValue = rawValue }
    public static let container = SafeAreaRegions(rawValue: 1)
    public static let keyboard = SafeAreaRegions(rawValue: 2)
    public static let all: SafeAreaRegions = [.container, .keyboard]
}

public enum VerticalEdge: Int8, CaseIterable, Codable, Hashable, Sendable {
    case top, bottom
    public struct Set: OptionSet, Hashable, Sendable {
        public let rawValue: Int8
        public init(rawValue: Int8) { self.rawValue = rawValue }
        public init(_ edge: VerticalEdge) { self.rawValue = edge == .top ? 1 : 2 }
        public static let top = Set(rawValue: 1)
        public static let bottom = Set(rawValue: 2)
        public static let all: Set = [.top, .bottom]
    }
}

/// Which interactions a `.contentShape` defines. Only `.interaction` changes hit testing on iOS.
public struct ContentShapeKinds: OptionSet, Sendable {
    public let rawValue: Int
    public init(rawValue: Int) { self.rawValue = rawValue }
    public static let interaction = ContentShapeKinds(rawValue: 1 << 0)
    public static let dragPreview = ContentShapeKinds(rawValue: 1 << 1)
    public static let contextMenuPreview = ContentShapeKinds(rawValue: 1 << 2)
    public static let hoverEffect = ContentShapeKinds(rawValue: 1 << 3)
    public static let focusEffect = ContentShapeKinds(rawValue: 1 << 4)
    public static let accessibility = ContentShapeKinds(rawValue: 1 << 5)
}

// MARK: - Coordinate spaces

public protocol CoordinateSpaceProtocol {
    var coordinateSpace: CoordinateSpace { get }
}

extension CoordinateSpace {
    /// The innermost enclosing scroll view's visible frame.
    public static var scrollView: CoordinateSpace { .named(_ScrollSpace(axis: nil)) }
    public static func scrollView(axis: Axis) -> CoordinateSpace { .named(_ScrollSpace(axis: axis)) }
    public var isGlobal: Bool { self == .global }
    public var isLocal: Bool { self == .local }
}

public struct NamedCoordinateSpace: CoordinateSpaceProtocol, Equatable {
    let name: AnyHashable
    public var coordinateSpace: CoordinateSpace { .named(name) }
    public static func == (a: NamedCoordinateSpace, b: NamedCoordinateSpace) -> Bool { a.name == b.name }
}

public struct LocalCoordinateSpace: CoordinateSpaceProtocol {
    public init() {}
    public var coordinateSpace: CoordinateSpace { .local }
}

public struct GlobalCoordinateSpace: CoordinateSpaceProtocol {
    public init() {}
    public var coordinateSpace: CoordinateSpace { .global }
}

extension CoordinateSpaceProtocol where Self == NamedCoordinateSpace {
    public static func named(_ name: some Hashable) -> NamedCoordinateSpace { NamedCoordinateSpace(name: AnyHashable(name)) }
    public static var scrollView: NamedCoordinateSpace { NamedCoordinateSpace(name: AnyHashable(_ScrollSpace(axis: nil))) }
    public static func scrollView(axis: Axis) -> NamedCoordinateSpace { NamedCoordinateSpace(name: AnyHashable(_ScrollSpace(axis: axis))) }
}

extension CoordinateSpaceProtocol where Self == LocalCoordinateSpace {
    public static var local: LocalCoordinateSpace { LocalCoordinateSpace() }
}

extension CoordinateSpaceProtocol where Self == GlobalCoordinateSpace {
    public static var global: GlobalCoordinateSpace { GlobalCoordinateSpace() }
}

/// The name `CoordinateSpace.scrollView` stands for: the nearest scroll view (of one axis, when given).
struct _ScrollSpace: Hashable {
    let axis: Axis?
    var name: String { axis.map { $0 == .vertical ? "#scroll:vertical" : "#scroll:horizontal" } ?? "#scroll" }
}

func _spaceName(_ name: AnyHashable) -> String {
    if let s = name.base as? _ScrollSpace { return s.name }
    if let s = name.base as? String { return s }
    return String(describing: name.base)
}

/// Named spaces declared by the latest evaluation, and the frames the host reported for them (`geometry` messages,
/// keyed `<view id>#space:<name>`). A name resolves to its nearest declaring ancestor (or the view itself).
final class _Spaces {
    static let shared = _Spaces()
    var names: [(path: String, name: String)] = []
    var scrolls: [(path: String, axis: String)] = []
    /// Some lookup asked for a scroll view's space: scroll views report their frames from now on.
    var wantScroll = false

    func reset() { names.removeAll(keepingCapacity: true); scrolls.removeAll(keepingCapacity: true) }

    static func isAncestor(_ p: String, of q: String) -> Bool {
        p == q || q.hasPrefix(p + "/") || q.hasPrefix(p + "#") || q.hasPrefix(p + "~")
    }

    /// Global frame of the space `name` as seen from the view at `path`, if the host has reported it.
    func frame(_ name: String, for path: String) -> CGRect? {
        let key: String
        if name.hasPrefix("#scroll") {
            let axis = name.split(separator: ":").dropFirst().first.map(String.init)
            guard let s = scrolls.filter({ _Spaces.isAncestor($0.path, of: path) && (axis == nil || $0.axis == axis || $0.axis == "both") })
                .max(by: { $0.path.count < $1.path.count }) else { return nil }
            key = "\(s.path)#space:#scroll:\(s.axis)"
            if _Runtime.shared.geometries[key] == nil, !wantScroll { wantScroll = true; _Runtime.shared.dirty = true }
        } else {
            guard let p = names.filter({ $0.name == name && _Spaces.isAncestor($0.path, of: path) })
                .max(by: { $0.path.count < $1.path.count }) else { return nil }
            key = "\(p.path)#space:\(name)"
        }
        guard let g = _Runtime.shared.geometries[key] else { return nil }
        return CGRect(x: g.x, y: g.y, width: g.w, height: g.h)
    }
}

extension GeometryProxy {
    public func frame(in coordinateSpace: some CoordinateSpaceProtocol) -> CGRect { frame(in: coordinateSpace.coordinateSpace) }

    /// The frame of a named space in this view's local coordinates, or nil when no enclosing view declares it.
    public func bounds(of coordinateSpace: NamedCoordinateSpace) -> CGRect? {
        guard let f = _Spaces.shared.frame(_spaceName(coordinateSpace.name), for: path) else { return nil }
        return CGRect(x: f.minX - geo.x, y: f.minY - geo.y, width: f.width, height: f.height)
    }
}

// MARK: - Modifiers

/// Appends a modifier whose view is evaluated at `path + "/<prefix><n>"`, `n` counting earlier ones of the same key.
struct _ViewModifierNode<Content: View>: View, _Flattenable {
    typealias Body = Never
    var body: Never { fatalError() }
    let content: Content
    let key: String, prefix: String
    let make: (String) -> Node
    func _children(_ path: String) -> [Node] {
        _modTargets(content, path).enumerated().map { i, c in
            var n = c
            var mods = (n["modifiers"] as? [Node]) ?? []
            let count = mods.filter { $0[key] != nil }.count
            mods.append([key: make(path + (i == 0 ? "" : "~\(i)") + "/\(prefix)\(count)")])
            n["modifiers"] = mods
            return n
        }
    }
}

extension View {
    public func fixedSize() -> some View { fixedSize(horizontal: true, vertical: true) }
    public func fixedSize(horizontal: Bool, vertical: Bool) -> some View {
        _modified { ["fixedSize": ["horizontal": horizontal, "vertical": vertical]] }
    }

    public func hidden() -> some View { _modified { ["hidden": NSNull()] } }

    public func zIndex(_ value: Double) -> some View { _modified { ["zIndex": value] } }

    public func position(_ position: CGPoint) -> some View { self.position(x: position.x, y: position.y) }
    public func position(x: CGFloat = 0, y: CGFloat = 0) -> some View {
        _modified { ["position": ["x": Double(x), "y": Double(y)]] }
    }

    public func ignoresSafeArea(_ regions: SafeAreaRegions = .all, edges: Edge.Set = .all) -> some View {
        _modified { ["ignoresSafeArea": ["regions": Int(regions.rawValue), "edges": Int(edges.rawValue)]] }
    }
    public func edgesIgnoringSafeArea(_ edges: Edge.Set) -> some View { ignoresSafeArea(.container, edges: edges) }

    public func safeAreaInset<V: View>(edge: VerticalEdge, alignment: HorizontalAlignment = .center, spacing: CGFloat? = nil,
                                       @ViewBuilder content: () -> V) -> some View {
        _safeAreaInset(edge == .top ? "top" : "bottom", alignment.name, spacing, content())
    }
    public func safeAreaInset<V: View>(edge: HorizontalEdge, alignment: VerticalAlignment = .center, spacing: CGFloat? = nil,
                                       @ViewBuilder content: () -> V) -> some View {
        _safeAreaInset(edge == .leading ? "leading" : "trailing", alignment.name, spacing, content())
    }
    func _safeAreaInset<V: View>(_ edge: String, _ alignment: String, _ spacing: CGFloat?, _ view: V) -> some View {
        _ViewModifierNode(content: self, key: "safeAreaInset", prefix: "inset") { path in
            var j: Node = ["edge": edge, "alignment": alignment, "view": _eval(view, path)]
            if let spacing { j["spacing"] = Double(spacing) }
            return j
        }
    }

    public func safeAreaPadding(_ insets: EdgeInsets) -> some View {
        _modified { ["safeAreaPadding": ["top": Double(insets.top), "leading": Double(insets.leading),
                                         "bottom": Double(insets.bottom), "trailing": Double(insets.trailing)]] }
    }
    public func safeAreaPadding(_ edges: Edge.Set = .all, _ length: CGFloat? = nil) -> some View {
        let l = length ?? 16
        return safeAreaPadding(EdgeInsets(top: edges.contains(.top) ? l : 0, leading: edges.contains(.leading) ? l : 0,
                                          bottom: edges.contains(.bottom) ? l : 0, trailing: edges.contains(.trailing) ? l : 0))
    }
    public func safeAreaPadding(_ length: CGFloat) -> some View { safeAreaPadding(.all, length) }

    public func contentShape<S: Shape>(_ shape: S, eoFill: Bool = false) -> some View {
        contentShape(.interaction, shape, eoFill: eoFill)
    }
    public func contentShape<S: Shape>(_ kind: ContentShapeKinds, _ shape: S, eoFill: Bool = false) -> some View {
        _ViewModifierNode(content: self, key: "contentShape", prefix: "cs") { path in
            var j: Node = ["view": _eval(shape, path)]
            if eoFill { j["eoFill"] = true }
            if !kind.contains(.interaction) { j["interaction"] = false }
            return j
        }
    }

    /// A color passed alone is a `ShapeStyle` background, as on iOS: it ignores the safe-area edges it touches.
    public func background(_ color: Color, ignoresSafeAreaEdges edges: Edge.Set = .all) -> some View {
        background(color.ignoresSafeArea(edges: edges), alignment: .center)
    }
    public func overlay(_ color: Color, ignoresSafeAreaEdges edges: Edge.Set = .all) -> some View {
        overlay(color.ignoresSafeArea(edges: edges), alignment: .center)
    }

    public func allowsHitTesting(_ enabled: Bool) -> some View { _modified { ["allowsHitTesting": enabled] } }

    public func border<S: ShapeStyle>(_ content: S, width: CGFloat = 1) -> some View {
        overlay(Rectangle().strokeBorder(content, lineWidth: width))
    }

    public func aspectRatio(_ aspectRatio: CGFloat? = nil, contentMode: ContentMode) -> some View {
        _AspectView(content: self, ratio: aspectRatio.map { Double($0) }, mode: contentMode == .fit ? "fit" : "fill")
    }
    public func aspectRatio(_ aspectRatio: CGSize, contentMode: ContentMode) -> some View {
        self.aspectRatio(aspectRatio.height == 0 ? nil : aspectRatio.width / aspectRatio.height, contentMode: contentMode)
    }
    public func scaledToFit() -> some View { aspectRatio(contentMode: .fit) }
    public func scaledToFill() -> some View { aspectRatio(contentMode: .fill) }

    public func coordinateSpace(_ name: NamedCoordinateSpace) -> some View { _coordinateSpace(_spaceName(name.name)) }
    public func coordinateSpace<T: Hashable>(name: T) -> some View { _coordinateSpace(_spaceName(AnyHashable(name))) }
    func _coordinateSpace(_ name: String) -> some View { _CoordinateSpaceView(content: self, name: name) }
}

/// `.coordinateSpace`: declared before the content is evaluated, so readers inside resolve it in the same pass.
struct _CoordinateSpaceView<Content: View>: View, _Flattenable {
    typealias Body = Never
    var body: Never { fatalError() }
    let content: Content
    let name: String
    func _children(_ path: String) -> [Node] {
        let spaces = _Spaces.shared
        spaces.names.append((path, name))
        return _modTargets(content, path).map { c in
            var n = c
            if let id = n["id"] as? String, id != path { spaces.names.append((id, name)) }
            n["modifiers"] = ((n["modifiers"] as? [Node]) ?? []) + [["coordinateSpace": name]]
            return n
        }
    }
}

/// `.aspectRatio`: a resizable image without a ratio keeps its own (`contentMode` on the image node); every other
/// view gets the `aspectRatio` modifier.
struct _AspectView<Content: View>: View, _Flattenable {
    typealias Body = Never
    var body: Never { fatalError() }
    let content: Content
    let ratio: Double?
    let mode: String
    func _children(_ path: String) -> [Node] {
        _modTargets(content, path).map { c in
            var n = c
            if ratio == nil, n["kind"] as? String == "image", n["contentMode"] == nil {
                n["contentMode"] = mode
                return n
            }
            var j: Node = ["contentMode": mode]
            if let ratio, ratio.isFinite, ratio > 0 { j["ratio"] = ratio }
            n["modifiers"] = ((n["modifiers"] as? [Node]) ?? []) + [["aspectRatio": j]]
            return n
        }
    }
}

// MARK: - Coordinate spaces in gestures

extension DragGesture {
    @_disfavoredOverload
    public init(minimumDistance: CGFloat = 10, coordinateSpace: some CoordinateSpaceProtocol) {
        self.init(minimumDistance: minimumDistance, coordinateSpace: coordinateSpace.coordinateSpace)
    }
}

extension SpatialTapGesture {
    @_disfavoredOverload
    public init(count: Int = 1, coordinateSpace: some CoordinateSpaceProtocol) {
        self.init(count: count, coordinateSpace: coordinateSpace.coordinateSpace)
    }
}

extension View {
    @_disfavoredOverload
    public func onTapGesture(count: Int = 1, coordinateSpace: some CoordinateSpaceProtocol, perform action: @escaping (CGPoint) -> Void) -> some View {
        onTapGesture(count: count, coordinateSpace: coordinateSpace.coordinateSpace, perform: action)
    }
}
