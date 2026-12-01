#if os(WASI)
import WASILibc
#else
import Foundation
#endif

// List row and section modifiers (docs/protocol.md section T): row backgrounds, insets and separators, section
// separators, row and section spacing, header prominence, section actions, delete / move opt-outs and the default
// minimum row height. Row modifiers are view traits: each one applies to every row its content flattens to (a ForEach,
// Group or Section applies it to all of their rows), and an inner one wins over an outer one.

// MARK: - Supporting types

/// A top or bottom edge (`listRowSeparator(_:edges:)`).
public enum VerticalEdge: Int8, CaseIterable, Hashable, Sendable {
    case top, bottom
    public struct Set: OptionSet, Hashable, Sendable {
        public let rawValue: Int8
        public init(rawValue: Int8) { self.rawValue = rawValue }
        public init(_ edge: VerticalEdge) { self.init(rawValue: edge == .top ? 1 : 2) }
        public static let top = Set(rawValue: 1)
        public static let bottom = Set(rawValue: 2)
        public static let all: Set = [.top, .bottom]
    }
}

/// How prominent a section header is (`.headerProminence`): `.increased` draws it in bold primary title text.
public enum Prominence: Hashable, Sendable {
    case standard, increased
}

/// Spacing between adjacent list sections (`.listSectionSpacing`).
public struct ListSectionSpacing: Hashable, Sendable {
    let json: _ListSpacingJSON
    public static let `default` = ListSectionSpacing(json: .named("default"))
    public static let compact = ListSectionSpacing(json: .named("compact"))
    public static func custom(_ spacing: CGFloat) -> ListSectionSpacing { ListSectionSpacing(json: .points(Double(spacing))) }
}
enum _ListSpacingJSON: Hashable, Sendable {
    case named(String), points(Double)
    var any: Any { switch self { case .named(let s): return s; case .points(let p): return p } }
}

struct _DefaultMinListRowHeightKey: EnvironmentKey { static let defaultValue: CGFloat = _defaultMinListRowHeight }
struct _HeaderProminenceKey: EnvironmentKey { static let defaultValue = Prominence.standard }
struct _ListRowSpacingKey: EnvironmentKey { static let defaultValue: CGFloat? = nil }
struct _ListSectionSpacingKey: EnvironmentKey { static let defaultValue: ListSectionSpacing? = nil }

/// `\.defaultMinListRowHeight` on iOS 26 and 27 (a one-line text row is this tall).
let _defaultMinListRowHeight: CGFloat = 52

extension EnvironmentValues {
    /// The least height of a list row; content and its padding can make a row taller.
    public var defaultMinListRowHeight: CGFloat {
        get { self[_DefaultMinListRowHeightKey.self] }
        set { self[_DefaultMinListRowHeightKey.self] = newValue }
    }
    public var headerProminence: Prominence {
        get { self[_HeaderProminenceKey.self] }
        set { self[_HeaderProminenceKey.self] = newValue }
    }
    var _listRowSpacing: CGFloat? {
        get { self[_ListRowSpacingKey.self] }
        set { self[_ListRowSpacingKey.self] = newValue }
    }
    var _listSectionSpacing: ListSectionSpacing? {
        get { self[_ListSectionSpacingKey.self] }
        set { self[_ListSectionSpacingKey.self] = newValue }
    }
}

// MARK: - Traits

/// Applies a list trait to every row (and section) its content flattens to.
struct _ListTraitView<Content: View>: View, _Flattenable {
    typealias Body = Never
    var body: Never { fatalError() }
    let content: Content
    /// Partial `listRow` fields for each row (given the row's id).
    var row: ((String) -> Node)?
    /// Partial section fields (on a section, or hoisted from a row to its section).
    var section: Node?
    /// Row metadata edits (delete / move opt-outs), by row id.
    var meta: ((inout _RowMeta) -> Void)?

    func _children(_ path: String) -> [Node] {
        SwiftUI._children(content, path).map(apply)
    }

    func apply(_ n: Node) -> Node {
        var n = n
        if n["kind"] as? String == "_section" {
            n["rows"] = ((n["rows"] as? [Node]) ?? []).map(apply)
            if let section { n["_traits"] = _mergeTraits(n["_traits"] as? Node ?? [:], section) }
            return n
        }
        // A row's traits live beside its delete / move metadata (keyed by node id), read back by `List`; a view that
        // is not a list row never reads them.
        guard let id = n["id"] as? String else { return n }
        let rt = _Runtime.shared
        var m = rt.rowMeta[id] ?? _RowMeta()
        // A container with one child shares its id: traits set on the child belong to the child, not to the row.
        let kind = n["kind"] as? String
        if m.traitKind != kind { m.traits = [:]; m.sectionTraits = [:]; m.deleteDisabled = nil; m.moveDisabled = nil }
        m.traitKind = kind
        meta?(&m)
        if let r = row?(id) { m.traits = _mergeTraits(m.traits, r) }
        if let section { m.sectionTraits = _mergeTraits(m.sectionTraits, section) }
        rt.rowMeta[id] = m
        return n
    }
}

/// Merge an outer modifier's trait fields (`outer`) under the ones already set by inner modifiers (`inner`): as in
/// SwiftUI the innermost value wins (`Text("a").listRowBackground(.yellow).listRowBackground(.green)` is yellow; iOS
/// 27.2). Per-edge objects merge edge by edge. `NSNull` is an explicit reset that still wins; `_cleanTraits` drops it.
func _mergeTraits(_ inner: Node, _ outer: Node) -> Node {
    var out = inner
    for (k, v) in outer {
        guard let have = out[k] else { out[k] = v; continue }
        if let h = have as? Node, let o = v as? Node, k != "background" {
            out[k] = h.merging(o) { i, _ in i }
        }
    }
    return out
}

/// Trait fields without their resets (`NSNull`) and empty per-edge objects.
func _cleanTraits(_ t: Node) -> Node {
    var out: Node = [:]
    for (k, v) in t where !(v is NSNull) {
        if let o = v as? Node, k != "background" {
            let e = o.filter { !($0.value is NSNull) }
            if !e.isEmpty { out[k] = e }
        } else {
            out[k] = v
        }
    }
    return out
}

/// A row's merged `listRow` trait fields and the section fields it carries.
func _listTraits(_ row: Node) -> (Node, Node) {
    guard let id = row["id"] as? String, let m = _Runtime.shared.rowMeta[id], m.traitKind == row["kind"] as? String else { return ([:], [:]) }
    return (_cleanTraits(m.traits), m.sectionTraits)
}

func _visibilityName(_ v: Visibility) -> Any {
    switch v {
    case .automatic: return NSNull()
    case .visible: return "visible"
    case .hidden: return "hidden"
    }
}

func _edges(_ e: VerticalEdge.Set, _ value: Any) -> Node {
    var n: Node = [:]
    if e.contains(.top) { n["top"] = value }
    if e.contains(.bottom) { n["bottom"] = value }
    return n
}

extension View {
    /// The view drawn behind the row (in place of the cell's own background). `nil` restores the default.
    public func listRowBackground<V: View>(_ view: V?) -> some View {
        _ListTraitView(content: self, row: { path in
            guard let view else { return ["background": NSNull()] }
            return ["background": _without({ $0.inList = false }) { _eval(view, path + "#rowbg") }]
        })
    }
    /// The row's content insets. `nil` restores the default insets.
    public func listRowInsets(_ insets: EdgeInsets?) -> some View {
        _ListTraitView(content: self, row: { _ in
            guard let i = insets else { return ["insets": NSNull()] }
            return ["insets": ["top": Double(i.top), "leading": Double(i.leading), "bottom": Double(i.bottom), "trailing": Double(i.trailing)] as Node]
        })
    }
    /// Sets `edges` of the row's content insets to `length` (`nil`: those edges' default).
    public func listRowInsets(_ edges: Edge.Set = .all, _ length: CGFloat?) -> some View {
        _ListTraitView(content: self, row: { _ in
            let v: Any = length.map { Double($0) } ?? NSNull()
            var n: Node = [:]
            if edges.contains(.top) { n["top"] = v }
            if edges.contains(.leading) { n["leading"] = v }
            if edges.contains(.bottom) { n["bottom"] = v }
            if edges.contains(.trailing) { n["trailing"] = v }
            return ["insets": n]
        })
    }
    /// Shows or hides the separator above (`.top`) and below (`.bottom`) the row.
    public func listRowSeparator(_ visibility: Visibility, edges: VerticalEdge.Set = .all) -> some View {
        _ListTraitView(content: self, row: { _ in ["separator": _edges(edges, _visibilityName(visibility))] })
    }
    /// The color of the separators above and below the row. `nil` restores the default.
    public func listRowSeparatorTint(_ color: Color?, edges: VerticalEdge.Set = .all) -> some View {
        _ListTraitView(content: self, row: { _ in ["separatorTint": _edges(edges, color.map { $0.json as Any } ?? NSNull())] })
    }
    /// Shows or hides the separator at the top and bottom of the section (or of the section this row is in).
    public func listSectionSeparator(_ visibility: Visibility, edges: VerticalEdge.Set = .all) -> some View {
        _ListTraitView(content: self, section: ["separator": _edges(edges, _visibilityName(visibility))])
    }
    /// Spacing between the rows of the list (each row becomes its own card in grouped styles). `nil`: no extra space.
    public func listRowSpacing(_ spacing: CGFloat?) -> some View { _settingEnvironment(\._listRowSpacing, spacing) }
    /// Spacing between this section (or every section of this list) and its neighbours.
    public func listSectionSpacing(_ spacing: ListSectionSpacing) -> some View { _settingEnvironment(\._listSectionSpacing, spacing) }
    public func listSectionSpacing(_ spacing: CGFloat) -> some View { listSectionSpacing(.custom(spacing)) }
    /// Section headers below draw in bold primary title text when `.increased`.
    public func headerProminence(_ prominence: Prominence) -> some View { _settingEnvironment(\.headerProminence, prominence) }
    /// Whether the row's delete action (swipe to delete, the edit-mode delete control) is off.
    public func deleteDisabled(_ isDisabled: Bool) -> some View {
        _ListTraitView(content: self, meta: { if $0.deleteDisabled == nil { $0.deleteDisabled = isDisabled } })
    }
    /// Whether the row's reorder handle is off in edit mode.
    public func moveDisabled(_ isDisabled: Bool) -> some View {
        _ListTraitView(content: self, meta: { if $0.moveDisabled == nil { $0.moveDisabled = isDisabled } })
    }
    /// Rows added after the section's content (on iPhone they draw as more rows of the section).
    public func sectionActions<Content: View>(@ViewBuilder content: () -> Content) -> some View {
        _SectionActionsView(content: self, actions: content())
    }
}

struct _SectionActionsView<Content: View, Actions: View>: View, _Flattenable {
    typealias Body = Never
    var body: Never { fatalError() }
    let content: Content, actions: Actions
    func _children(_ path: String) -> [Node] {
        SwiftUI._children(content, path).map { n in
            guard n["kind"] as? String == "_section" else { return n }
            var s = n
            // Collapsed sections send no rows, so no actions either.
            if s["expanded"] as? Bool == false { return s }
            s["rows"] = ((s["rows"] as? [Node]) ?? []) + SwiftUI._children(actions, path + "#actions")
            return s
        }
    }
}

/// Section fields from the environment at the section: spacing and header prominence.
func _sectionEnvironment(_ n: inout Node) {
    let env = EnvironmentValues()
    if let s = env._listSectionSpacing { n["spacing"] = s.json.any }
    if env.headerProminence == .increased { n["prominence"] = "increased" }
}

/// The list's `listLayout` modifier from the environment at the list: row spacing and minimum row height.
func _listLayout() -> Node? {
    let env = EnvironmentValues()
    var n: Node = [:]
    if let s = env._listRowSpacing { n["rowSpacing"] = Double(s) }
    if env.defaultMinListRowHeight != _defaultMinListRowHeight { n["minRowHeight"] = Double(env.defaultMinListRowHeight) }
    return n.isEmpty ? nil : ["listLayout": n]
}
